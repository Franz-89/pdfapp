//! The clipboard: what was added to a page, texts and images, from here and from other programs.
//!
//! Only the text is given at once. The rest is made when somebody asks for it, which Windows says
//! with a message.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::time::Duration;

use pdfapp_desk::editor::{Clip, Picture};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::Graphics::Gdi::{
    BI_BITFIELDS, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, SRCCOPY, SelectObject, StretchDIBits,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardOwner,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::core::{Error, HSTRING, Result, w};

use super::Shell;
use crate::ui::{Copied, Event, Pasted};

const TEXT: u32 = CF_UNICODETEXT.0 as u32;
const IMAGE: u32 = CF_DIB.0 as u32;
/// The newer form, which can say what is seen through.
const CLEAR_IMAGE: u32 = CF_DIBV5.0 as u32;
const FILES: u32 = CF_HDROP.0 as u32;

/// The clipboard is of the whole computer: it is given back at the end.
struct Open;

impl Open {
    /// Another program can have it for a moment: up to half a second it is waited for.
    fn of(shell: &Shell) -> Option<Open> {
        const TIMES: usize = 50;
        for _ in 0..TIMES {
            // SAFETY: a window of ours.
            if unsafe { OpenClipboard(Some(shell.window())) }.is_ok() {
                return Some(Open);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: it was opened.
        let _ = unsafe { CloseClipboard() };
    }
}

/// The number that Windows gives to our own format, and to that of the PNGs.
fn objects() -> u32 {
    // SAFETY: Windows copies the name.
    unsafe { RegisterClipboardFormatW(&HSTRING::from(Clip::TYPE)) }
}

fn png() -> u32 {
    // SAFETY: as above.
    unsafe { RegisterClipboardFormatW(w!("PNG")) }
}

/// Gives some bytes to the clipboard, which is open.
fn put(format: u32, bytes: &[u8]) -> Result<()> {
    // SAFETY: the memory is as large as the bytes. From when the clipboard has it, it is not ours.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1))?;
        let place = GlobalLock(memory).cast::<u8>();
        if place.is_null() {
            let _ = GlobalFree(Some(memory));
            return Err(Error::from_thread());
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), place, bytes.len());
        let _ = GlobalUnlock(memory);
        if let Err(error) = SetClipboardData(format, Some(HANDLE(memory.0))) {
            let _ = GlobalFree(Some(memory));
            return Err(error);
        }
        Ok(())
    }
}

/// A copy of what is in the clipboard, which is open, in this format.
fn take(format: u32) -> Option<Vec<u8>> {
    // SAFETY: the memory is read while it is locked, for as much as Windows says that it is.
    unsafe {
        let memory = HGLOBAL(GetClipboardData(format).ok()?.0);
        let place = GlobalLock(memory).cast::<u8>();
        if place.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(place, GlobalSize(memory)).to_vec();
        let _ = GlobalUnlock(memory);
        Some(bytes)
    }
}

fn has(format: u32) -> bool {
    // SAFETY: only reads.
    unsafe { IsClipboardFormatAvailable(format) }.is_ok()
}

/// Which of these the other program has put there itself: Windows tells them in that order, and then
/// those that it can make.
fn first_of(formats: [u32; 2]) -> Option<u32> {
    let mut format = 0;
    loop {
        // SAFETY: only reads, with the clipboard open.
        format = unsafe { EnumClipboardFormats(format) };
        if format == 0 || formats.contains(&format) {
            return (format != 0).then_some(format);
        }
    }
}

/// A text as the clipboard has it, until its zero.
fn text_of(bytes: &[u8]) -> String {
    let units = bytes.as_chunks::<2>().0.iter();
    let units = units.map(|pair| u16::from_le_bytes(*pair));
    let units: Vec<u16> = units.take_while(|unit| *unit != 0).collect();
    String::from_utf16_lossy(&units)
}

impl Shell {
    /// Returns whether all of it is there now: what is cut may be removed only then.
    pub(super) fn copy(&self, copied: Copied) -> bool {
        let Some(_open) = Open::of(self) else {
            return false;
        };
        let text: Vec<u8> = copied
            .text
            .replace('\n', "\r\n")
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        let (has_text, has_objects) = (!copied.text.is_empty(), copied.clip.is_some());
        let has_picture = copied.picture.is_some();
        // SAFETY: the clipboard is open. Windows says to who had it before, also to us, that it is
        // empty now.
        unsafe {
            if EmptyClipboard().is_err() {
                return false;
            }
            // Without the data: they are asked for later.
            if has_objects {
                let _ = SetClipboardData(objects(), None);
            }
            if has_picture {
                let _ = SetClipboardData(png(), None);
                let _ = SetClipboardData(IMAGE, None);
            }
        }
        let is_there = !has_text || put(TEXT, &text).is_ok();
        self.copied.replace(Some(copied));
        is_there
    }

    /// Somebody wants what was copied, in a format in which it is not there yet. The clipboard is open.
    pub(super) fn render_copied(&self, format: u32) {
        let copied = self.copied.borrow();
        let Some(copied) = &*copied else {
            return;
        };
        let bytes = if format == objects() {
            copied.clip.as_ref().and_then(|clip| clip.to_bytes().ok())
        } else if format == png() {
            copied.picture.as_ref().and_then(|picture| {
                let bitmap = &picture.bitmap;
                written(
                    bitmap.width,
                    bitmap.height,
                    &bitmap.rgba,
                    png::ColorType::Rgba,
                )
            })
        } else if format == IMAGE {
            copied.picture.as_ref().map(|picture| dib_of(picture))
        } else {
            None
        };
        if let Some(bytes) = bytes {
            let _ = put(format, &bytes);
        }
    }

    /// The window goes, and what was copied stays for the others.
    pub(super) fn render_all_copied(&self) {
        // SAFETY: only reads.
        let is_ours = unsafe { GetClipboardOwner() }.is_ok_and(|owner| owner == self.window());
        let Some(_open) = Open::of(self).filter(|_| is_ours) else {
            return;
        };
        for format in [objects(), png(), IMAGE] {
            self.render_copied(format);
        }
    }

    /// Another program has copied something.
    pub(super) fn forget_copied(&self) {
        self.copied.replace(None);
    }

    /// Reads what is there now. Images are given back later: to turn them into a file takes a while.
    pub(super) fn paste(&self, only_text: bool) {
        let own = {
            // SAFETY: only reads.
            let is_ours = unsafe { GetClipboardOwner() }.is_ok_and(|owner| owner == self.window());
            let copied = self.copied.borrow();
            copied
                .as_ref()
                .filter(|_| is_ours && !only_text)
                .and_then(|copied| copied.clip.clone())
        };
        if let Some(clip) = own {
            self.inbox.send(Event::Pasted(Pasted::Clip(clip)));
            return;
        }
        let Some(_open) = Open::of(self) else {
            return;
        };
        if !only_text {
            if let Some(bytes) = has(objects()).then(|| take(objects())).flatten() {
                self.inbox.send(Event::Pasted(Pasted::Objects(bytes)));
                return;
            }
            let files = has(FILES).then(files).unwrap_or_default();
            if !files.is_empty() {
                self.inbox.send(Event::Pasted(Pasted::Files(files)));
                return;
            }
            // Some cells of a spreadsheet come as a text and as a picture of it: here one writes.
            let text = has(TEXT).then(|| take(TEXT)).flatten();
            let text = text.map(|bytes| text_of(&bytes));
            if let Some(text) = text.filter(|text| !text.trim().is_empty()) {
                self.inbox.send(Event::Pasted(Pasted::Text(text)));
                return;
            }
            if let Some(bytes) = has(png()).then(|| take(png())).flatten() {
                self.inbox.send(Event::Pasted(Pasted::Image(bytes)));
                return;
            }
            // Windows makes the one that is not there from the other, and loses what is seen through.
            if let Some(bytes) = first_of([CLEAR_IMAGE, IMAGE]).and_then(take) {
                self.read_image(bytes);
                return;
            }
        }
        if let Some(bytes) = has(TEXT).then(|| take(TEXT)).flatten() {
            let text = text_of(&bytes);
            self.inbox.send(Event::Pasted(Pasted::Text(text)));
        }
    }
}

/// Those that were copied in a folder. The clipboard is open.
fn files() -> Vec<PathBuf> {
    // SAFETY: the list belongs to the clipboard, and is read with room for each path.
    unsafe {
        let Ok(list) = GetClipboardData(FILES) else {
            return Vec::new();
        };
        let list = HDROP(list.0);
        (0..DragQueryFileW(list, u32::MAX, None))
            .map(|index| {
                let length = DragQueryFileW(list, index, None) as usize;
                let mut path = vec![0; length + 1];
                let length = DragQueryFileW(list, index, Some(&mut path)) as usize;
                PathBuf::from(OsString::from_wide(&path[..length]))
            })
            .collect()
    }
}

// Images.

/// As a PNG.
fn written(width: u32, height: u32, pixels: &[u8], color: png::ColorType) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(color);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(pixels).ok()?;
    writer.finish().ok()?;
    Some(bytes)
}

fn header(width: i32, height: i32) -> BITMAPINFOHEADER {
    BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width,
        biHeight: height,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    }
}

/// As the oldest programs want it: from below, and on white where it can be seen through.
fn dib_of(picture: &Picture) -> Vec<u8> {
    let bitmap = &picture.bitmap;
    let header = header(bitmap.width as i32, bitmap.height as i32);
    // SAFETY: a structure of numbers, without room between them.
    let start = unsafe {
        std::slice::from_raw_parts(
            (&raw const header).cast::<u8>(),
            size_of::<BITMAPINFOHEADER>(),
        )
    };
    let mut bytes = start.to_vec();
    let rows = bitmap.rgba.chunks_exact(bitmap.width.max(1) as usize * 4);
    for pixel in rows.rev().flat_map(|row| row.as_chunks::<4>().0) {
        let [red, green, blue, alpha] = pixel.map(u32::from);
        let on_white = |part: u32| ((part * alpha + 255 * (255 - alpha) + 127) / 255) as u8;
        bytes.extend([on_white(blue), on_white(green), on_white(red), 0]);
    }
    bytes
}

/// What is known of an image of the clipboard, every number of which was checked against its bytes.
struct Dib<'a> {
    width: i32,
    /// Below zero when the first row is that above.
    height: i32,
    bits: u16,
    /// Where each colour is in a pixel, when it is said.
    masks: Option<[u32; 3]>,
    /// The last byte of a pixel says how much it covers.
    has_alpha: bool,
    /// Blue, green, red and nothing, for the images that have few.
    colors: Vec<[u8; 4]>,
    /// All the rows, and no byte more.
    pixels: &'a [u8],
}

impl Dib<'_> {
    /// `None` when it is not one, when a byte is missing, and for those that are packed: nobody can say
    /// how much is read of those, and no program puts them there today.
    fn read(bytes: &[u8]) -> Option<Dib<'_>> {
        /// More pixels than any screen or camera has.
        const MOST: u64 = 200_000_000;
        // The one of always, and those that begin with the same numbers. The oldest one of all has
        // others in their places.
        const HEADERS: [u32; 5] = [40, 52, 56, 108, 124];
        let word = |at: usize| Some(u32::from_le_bytes(*bytes.get(at..)?.first_chunk()?));
        let half = |at: usize| Some(u16::from_le_bytes(*bytes.get(at..)?.first_chunk()?));
        let size = word(0).filter(|size| HEADERS.contains(size))?;
        let (width, height) = (word(4)? as i32, word(8)? as i32);
        let (bits, how, used) = (half(14)?, word(16)?, word(32)?);
        let rows = height.unsigned_abs();
        let is_real = width > 0 && height != 0 && height != i32::MIN;
        if !is_real || u64::from(width.unsigned_abs()) * u64::from(rows) > MOST {
            return None;
        }
        let has_masks = how == BI_BITFIELDS.0;
        let is_known = match bits {
            1 | 4 | 8 | 24 => how == BI_RGB.0,
            16 | 32 => how == BI_RGB.0 || has_masks,
            _ => false,
        };
        if !is_known {
            return None;
        }
        let mut start = size as usize;
        // They are after the oldest of the headers, and in the same place inside the others.
        let masks = match has_masks {
            true => Some([word(40)?, word(44)?, word(48)?]),
            false => None,
        };
        if has_masks && size == 40 {
            start += 12;
        }
        let most = if bits <= 8 { 1 << bits } else { 256 };
        let count = if bits <= 8 && used == 0 { most } else { used };
        if count > most {
            return None;
        }
        let table = bytes.get(start..)?.get(..count as usize * 4)?;
        let colors = table.as_chunks::<4>().0.to_vec();
        start += table.len();
        let row = (width as usize * usize::from(bits)).div_ceil(32) * 4;
        let length = row * rows as usize;
        // Some programs write the masks once more after a newer header, which has them already.
        let after = bytes.get(start..)?;
        let again = masks.map(|masks| masks.map(u32::to_le_bytes));
        let is_again = size > 40
            && after.len() >= length + 12
            && again.is_some_and(|again| after.starts_with(again.as_flattened()));
        let after = if is_again { &after[12..] } else { after };
        let pixels = after.get(..length)?;
        let has_alpha = bits == 32
            && size >= 56
            && word(52) == Some(0xFF00_0000)
            // Many leave it at zero everywhere, and mean an image like the others. Where nothing is seen
            // through it says nothing either.
            && pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0)
            && pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 255);
        Some(Dib {
            width,
            height,
            bits,
            masks,
            has_alpha,
            colors,
            pixels,
        })
    }
}

/// What Windows is told of an image: made here, and never what another program has written.
#[repr(C)]
struct Known {
    header: BITMAPINFOHEADER,
    /// Colours, or the three masks. There is room for all that a header can speak of.
    table: [[u8; 4]; 256],
}

impl Known {
    fn of(dib: &Dib) -> Known {
        let mut known = Known {
            header: header(dib.width, dib.height),
            table: [[0; 4]; 256],
        };
        known.header.biBitCount = dib.bits;
        if let Some(masks) = dib.masks {
            known.header.biCompression = BI_BITFIELDS.0;
            for (place, mask) in known.table.iter_mut().zip(masks) {
                *place = mask.to_le_bytes();
            }
        } else if dib.bits <= 8 {
            // Those that are not said are black: a pixel can name any of them.
            for (place, color) in known.table.iter_mut().zip(&dib.colors) {
                *place = *color;
            }
        }
        known
    }
}

/// An image of the clipboard as a PNG. Windows reads the pixels, however they are made.
pub(super) fn png_of(bytes: &[u8]) -> Option<Vec<u8>> {
    let dib = Dib::read(bytes)?;
    let known = Known::of(&dib);
    let (width, height) = (dib.width, dib.height.abs());
    let info = BITMAPINFO {
        bmiHeader: header(width, -height),
        ..Default::default()
    };
    // SAFETY: the header is ours, and its table has room for every colour. The pixels are all the rows
    // that it speaks of, checked in `Dib::read`. Those that are written have the size that is asked for.
    // What is made is deleted.
    let pixels = unsafe {
        let context = CreateCompatibleDC(None);
        let mut place = std::ptr::null_mut();
        let section = CreateDIBSection(Some(context), &info, DIB_RGB_COLORS, &mut place, None, 0);
        let Ok(section) = section else {
            let _ = DeleteDC(context);
            return None;
        };
        let before = SelectObject(context, section.into());
        let lines = StretchDIBits(
            context,
            0,
            0,
            width,
            height,
            0,
            0,
            width,
            height,
            Some(dib.pixels.as_ptr().cast()),
            (&raw const known).cast(),
            DIB_RGB_COLORS,
            SRCCOPY,
        );
        let _ = GdiFlush();
        let count = width as usize * height as usize * 4;
        let pixels = std::slice::from_raw_parts(place.cast::<u8>(), count).to_vec();
        SelectObject(context, before);
        let _ = DeleteObject(section.into());
        let _ = DeleteDC(context);
        if lines == 0 {
            return None;
        }
        pixels
    };
    let (wide, high) = (width as u32, height as u32);
    let from = pixels.as_chunks::<4>().0;
    if !dib.has_alpha {
        // Without a fourth channel that says nothing: whoever reads the file would have to take it away,
        // and that takes ten times as long as all the rest.
        let mut colors = vec![0; from.len() * 3];
        for (color, [blue, green, red, _]) in colors.as_chunks_mut::<3>().0.iter_mut().zip(from) {
            *color = [*red, *green, *blue];
        }
        return written(wide, high, &colors, png::ColorType::Rgb);
    }
    let row = width as usize * 4;
    let mut colors = vec![0; pixels.len()];
    for (line, ours) in colors.chunks_exact_mut(row).enumerate() {
        // Theirs begin from below, when the height is not below zero.
        let theirs = if dib.height > 0 {
            height as usize - 1 - line
        } else {
            line
        };
        let theirs = dib.pixels[theirs * row..][..row].as_chunks::<4>().0;
        let from = &from[line * width as usize..];
        for ((color, [blue, green, red, _]), theirs) in
            ours.as_chunks_mut::<4>().0.iter_mut().zip(from).zip(theirs)
        {
            *color = [*red, *green, *blue, theirs[3]];
        }
    }
    written(wide, high, &colors, png::ColorType::Rgba)
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Memory::{
        MEM_COMMIT, MEM_RESERVE, PAGE_NOACCESS, PAGE_READWRITE, VirtualAlloc, VirtualProtect,
    };

    use super::*;

    /// Two pixels wide and three high, from below: a red one in the corner.
    fn sample(bits: u16) -> Vec<u8> {
        let mut known = header(2, 3);
        known.biBitCount = bits;
        // SAFETY: as in `dib_of`.
        let start = unsafe {
            std::slice::from_raw_parts((&raw const known).cast::<u8>(), known.biSize as usize)
        };
        let mut bytes = start.to_vec();
        let pixel = |color: [u8; 3]| match bits {
            24 => color.to_vec(),
            _ => [color[0], color[1], color[2], 0].to_vec(),
        };
        for row in 0..3 {
            for column in 0..2 {
                let is_corner = row == 2 && column == 0;
                bytes.extend(pixel(if is_corner { [0, 0, 255] } else { [10, 20, 30] }));
            }
            if bits == 24 {
                bytes.extend([0, 0]);
            }
        }
        bytes
    }

    fn read(png: &[u8]) -> Vec<u8> {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(png));
        decoder.set_transformations(png::Transformations::ALPHA);
        let mut reader = decoder.read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut pixels).unwrap();
        pixels
    }

    #[test]
    fn an_image_of_the_clipboard_becomes_a_file() {
        for bits in [24, 32] {
            let pixels = read(&png_of(&sample(bits)).unwrap());
            assert_eq!(pixels[..4], [255, 0, 0, 255], "{bits}");
            assert_eq!(pixels[4..8], [30, 20, 10, 255], "{bits}");
            assert_eq!(pixels.len(), 2 * 3 * 4);
        }
    }

    /// The same image with another header, whose numbers are where they are always.
    fn with(bytes: &[u8], at: usize, number: u32) -> Vec<u8> {
        let mut other = bytes.to_vec();
        other[at..at + 4].copy_from_slice(&number.to_le_bytes());
        other
    }

    #[test]
    fn an_image_with_few_colors_and_one_with_masks() {
        // Two pixels of eight bits: the second colour and the first.
        let mut few = with(&sample(32)[..40], 8, 1);
        few[14..16].copy_from_slice(&8_u16.to_le_bytes());
        few[32..36].copy_from_slice(&2_u32.to_le_bytes());
        few.extend([10, 20, 30, 0, 0, 0, 255, 0]);
        few.extend([1, 0, 0, 0]);
        let pixels = read(&png_of(&few).unwrap());
        assert_eq!(pixels, [255, 0, 0, 255, 30, 20, 10, 255]);
        // A pixel that names a colour that is not said is black, and nothing else is read.
        let last = few.len() - 4;
        few[last] = 200;
        assert_eq!(read(&png_of(&few).unwrap())[..4], [0, 0, 0, 255]);

        // Red and blue change places.
        let whole = with(&sample(32), 16, BI_BITFIELDS.0);
        let masks = [0xFF_u32, 0xFF00, 0xFF_0000].map(u32::to_le_bytes);
        let masked = [&whole[..40], masks.as_flattened(), &whole[40..]].concat();
        assert_eq!(read(&png_of(&masked).unwrap())[..4], [0, 0, 255, 255]);
        assert!(png_of(&masked[..masked.len() - 1]).is_none());
    }

    /// Red on the left, and nothing at all on the right.
    #[test]
    fn what_is_seen_through_stays_so() {
        let of = |height: i32, repeats_masks: bool, right: [u8; 4]| {
            let mut bytes = vec![0_u8; 124];
            let mut set = |at: usize, value: u32| {
                bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
            };
            set(0, 124);
            set(4, 2);
            set(8, height as u32);
            set(12, 1 | 32 << 16);
            set(16, 3);
            let masks = [0xFF_0000_u32, 0xFF00, 0xFF];
            for (index, mask) in masks.into_iter().enumerate() {
                set(40 + index * 4, mask);
            }
            set(52, 0xFF00_0000);
            if repeats_masks {
                bytes.extend(masks.map(u32::to_le_bytes).as_flattened());
            }
            // The first row in memory is red, and the second blue.
            for color in [[0, 0, 255, 255], [255, 0, 0, 128]] {
                bytes.extend(color);
                bytes.extend(right);
            }
            read(&png_of(&bytes).unwrap())
        };
        let (red, blue) = ([255, 0, 0, 255], [0, 0, 255, 128]);
        let clear = [0; 4];
        for repeats in [false, true] {
            let from_above = of(-2, repeats, clear);
            assert_eq!(from_above, [red, clear, blue, clear].concat());
            assert_eq!(of(2, repeats, clear), [blue, clear, red, clear].concat());
        }
    }

    /// The fourth channel only where it says something: it makes everything after slow.
    #[test]
    fn what_is_whole_has_three_channels() {
        let color = |bytes: &[u8]| {
            let png = png_of(bytes).unwrap();
            let reader = png::Decoder::new(std::io::Cursor::new(png)).read_info();
            reader.unwrap().info().color_type
        };
        assert_eq!(color(&sample(24)), png::ColorType::Rgb);
        assert_eq!(color(&sample(32)), png::ColorType::Rgb);
        for (alpha, expected) in [
            (0, png::ColorType::Rgb),
            (255, png::ColorType::Rgb),
            (128, png::ColorType::Rgba),
        ] {
            let mut bytes = with(&[0_u8; 124], 0, 124);
            for (at, value) in [(4, 1), (8, 1), (12, 1 | 32 << 16), (52, 0xFF00_0000)] {
                bytes = with(&bytes, at, value);
            }
            bytes.extend([1, 2, 3, alpha]);
            assert_eq!(color(&bytes), expected, "{alpha}");
        }
    }

    #[test]
    fn an_image_that_says_nothing_of_what_is_seen_through_is_whole() {
        let mut bytes = with(&[0_u8; 124], 0, 124);
        for (at, value) in [(4, 1), (8, 1), (12, 1 | 32 << 16), (52, 0xFF00_0000)] {
            bytes = with(&bytes, at, value);
        }
        bytes.extend([1, 2, 3, 0]);
        assert_eq!(read(&png_of(&bytes).unwrap()), [3, 2, 1, 255]);
    }

    /// What another program writes there is not to be believed.
    #[test]
    fn no_header_makes_windows_read_what_is_not_there() {
        let whole = sample(32);
        assert!(png_of(&whole).is_some());
        // Packed, with more bytes than there are.
        for how in [1, 2, 4, 5, 6, u32::MAX] {
            let packed = with(&with(&whole, 16, how), 20, 1 << 30);
            assert!(png_of(&packed).is_none(), "{how}");
        }
        // Headers of other sizes, of which the oldest has its numbers elsewhere.
        for size in [0, 12, 16, 39, 41, 64, 125, u32::MAX] {
            assert!(png_of(&with(&whole, 0, size)).is_none(), "{size}");
        }
        // A newer one, which is not all there.
        assert!(png_of(&with(&whole, 0, 124)).is_none());
        for used in [257, 1 << 20, u32::MAX] {
            assert!(png_of(&with(&whole, 32, used)).is_none(), "{used}");
        }
        for bits in [0_u16, 2, 5, 8, 12, 48, 64, u16::MAX] {
            let mut other = whole.clone();
            other[14..16].copy_from_slice(&bits.to_le_bytes());
            assert!(png_of(&other).is_none(), "{bits}");
        }
        // The size that is said of the pixels is not used.
        assert!(png_of(&with(&whole, 20, u32::MAX)).is_some());
    }

    /// Some bytes just before memory that nobody can touch: to read one more ends the program.
    struct Guarded(*mut u8, usize);

    impl Guarded {
        const PAGE: usize = 4096;

        fn new() -> Guarded {
            // SAFETY: new memory, of which the second half is closed.
            unsafe {
                let place = VirtualAlloc(
                    None,
                    2 * Self::PAGE,
                    MEM_COMMIT | MEM_RESERVE,
                    PAGE_READWRITE,
                );
                let mut before = PAGE_READWRITE;
                let closed = place.byte_add(Self::PAGE);
                VirtualProtect(closed, Self::PAGE, PAGE_NOACCESS, &mut before).unwrap();
                Guarded(place.cast(), 0)
            }
        }

        fn holds(&mut self, bytes: &[u8]) -> &[u8] {
            assert!(bytes.len() <= Self::PAGE);
            self.1 = bytes.len();
            // SAFETY: up to the end of the half that can be used.
            unsafe {
                let place = self.0.add(Self::PAGE - bytes.len());
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), place, bytes.len());
                std::slice::from_raw_parts(place, bytes.len())
            }
        }
    }

    /// Whatever another program writes in a header, Windows reads only what is there: headers of every
    /// size and kind, few and many colours, rows from above and from below, and bytes that are missing.
    #[test]
    fn whatever_the_header_says_only_what_is_there_is_read() {
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = move |most: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % most
        };
        let mut guarded = Guarded::new();
        let (mut images, mut kinds) = (0, std::collections::BTreeSet::new());
        for _ in 0..60_000 {
            let bits = [0, 1, 4, 8, 16, 24, 32, 12, 64][next(9) as usize] as u16;
            let how = next(8) as u32;
            // Most of the times one of those that exist.
            let size = match next(3) {
                0 => 12 + next(113) as u32,
                _ => [12, 40, 52, 56, 64, 108, 124][next(7) as usize],
            };
            let (width, height) = (next(9) as i32, next(17) as i32 - 8);
            let used = match next(4) {
                0 => 0,
                1 => next(1 << 32) as u32,
                _ => next(258) as u32,
            };
            let mut bytes: Vec<u8> = (0..size.max(40)).map(|_| next(256) as u8).collect();
            let mut write = |at: usize, value: &[u8]| {
                bytes[at..at + value.len()].copy_from_slice(value);
            };
            write(0, &size.to_le_bytes());
            write(4, &width.to_le_bytes());
            write(8, &height.to_le_bytes());
            write(14, &bits.to_le_bytes());
            write(16, &how.to_le_bytes());
            write(20, &(next(1 << 32) as u32).to_le_bytes());
            write(32, &used.to_le_bytes());
            // As many as an image like this has, or a few less or more.
            let row = (width.unsigned_abs() as usize * usize::from(bits)).div_ceil(32) * 4;
            let table = if bits <= 8 && used == 0 {
                1 << bits
            } else {
                used.min(256) as usize
            };
            let masks = if how == 3 && size == 40 { 12 } else { 0 };
            let rest = masks + table * 4 + row * height.unsigned_abs() as usize;
            let rest = match next(3) {
                0 => rest.saturating_sub(next(5) as usize),
                1 => rest,
                _ => rest + next(5) as usize,
            };
            bytes.extend((0..rest).map(|_| next(256) as u8));
            // Windows does not take any masks: these are the usual ones, at the end of the oldest header.
            if how == 3 && bytes.len() >= 52 {
                let masks = match bits {
                    16 => [0xF800_u32, 0x07E0, 0x001F],
                    _ => [0xFF_0000, 0xFF00, 0xFF],
                };
                let masks = masks.map(u32::to_le_bytes);
                bytes[40..52].copy_from_slice(masks.as_flattened());
            }
            let held = guarded.holds(&bytes);
            if let Some(dib) = Dib::read(held) {
                let end = dib.pixels.as_ptr_range().end;
                assert!(end <= held.as_ptr_range().end);
                assert_eq!(dib.pixels.len(), row * height.unsigned_abs() as usize);
            }
            if png_of(held).is_some() {
                images += 1;
                kinds.insert((bits, how, height < 0));
            }
        }
        // Or it would say nothing.
        assert!(images > 500, "only {images} were images");
        let wanted = [1, 4, 8, 24].map(|bits| (bits, 0));
        let wanted = wanted
            .into_iter()
            .chain([(16, 0), (16, 3), (32, 0), (32, 3)]);
        for (bits, how) in wanted {
            for from_above in [false, true] {
                assert!(
                    kinds.contains(&(bits, how, from_above)),
                    "{bits} {how} {from_above}"
                );
            }
        }
        assert!(
            kinds.iter().all(|(_, how, _)| [0, 3].contains(how)),
            "{kinds:?}"
        );
    }

    #[test]
    fn what_is_not_whole_is_not_an_image() {
        let whole = sample(32);
        assert!(png_of(&whole[..whole.len() - 1]).is_none());
        assert!(png_of(&whole[..20]).is_none());
        let mut huge = whole.clone();
        huge[4..8].copy_from_slice(&i32::MAX.to_le_bytes());
        assert!(png_of(&huge).is_none());
        let mut other = whole;
        other[8..12].copy_from_slice(&i32::MIN.to_le_bytes());
        assert!(png_of(&other).is_none());
    }

    /// Does a reading beyond the end really end the program? One row more than there is, just before
    /// closed memory.
    #[test]
    #[ignore = "it may end the program"]
    fn review_one_row_too_many() {
        let mut guarded = Guarded::new();
        let pixels = vec![120_u8; 24 * 8];
        let held = guarded.holds(&pixels);
        for rows in [8, 9, 200] {
            let mut known = header(8, rows);
            known.biBitCount = 24;
            let info = BITMAPINFO {
                bmiHeader: header(8, -rows),
                ..Default::default()
            };
            let from = BITMAPINFO {
                bmiHeader: known,
                ..Default::default()
            };
            // SAFETY: none: this is what is tried.
            unsafe {
                let context = CreateCompatibleDC(None);
                let mut place = std::ptr::null_mut();
                let section =
                    CreateDIBSection(Some(context), &info, DIB_RGB_COLORS, &mut place, None, 0)
                        .unwrap();
                let before = SelectObject(context, section.into());
                println!("{rows} rows of the 8 that are there: asking");
                let lines = StretchDIBits(
                    context,
                    0,
                    0,
                    8,
                    rows,
                    0,
                    0,
                    8,
                    rows,
                    Some(held.as_ptr().cast()),
                    &from,
                    DIB_RGB_COLORS,
                    SRCCOPY,
                );
                println!("{rows} rows of the 8 that are there: Windows says {lines}");
                SelectObject(context, before);
                let _ = DeleteObject(section.into());
                let _ = DeleteDC(context);
            }
        }
    }

    /// Of those that are whole, how many does Windows refuse?
    #[test]
    #[ignore = "only counts"]
    fn review_whole_and_refused() {
        let (mut whole, mut refused) = (0, 0);
        let mut guarded = Guarded::new();
        for bits in [1_u16, 4, 8, 16, 24, 32] {
            for width in 1..40_i32 {
                for height in [-9_i32, -1, 1, 7] {
                    let mut bytes = with(&[0_u8; 40], 0, 40);
                    bytes = with(&bytes, 4, width as u32);
                    bytes = with(&bytes, 8, height as u32);
                    bytes = with(&bytes, 12, 1 | u32::from(bits) << 16);
                    let table = if bits <= 8 { 4 << bits } else { 0 };
                    let row = (width as usize * usize::from(bits)).div_ceil(32) * 4;
                    bytes.extend(vec![77_u8; table + row * height.unsigned_abs() as usize]);
                    let held = guarded.holds(&bytes);
                    if Dib::read(held).is_some() {
                        whole += 1;
                        if png_of(held).is_none() {
                            refused += 1;
                            if refused < 10 {
                                println!("refused: {bits} bits {width} x {height}");
                            }
                        }
                    }
                }
            }
        }
        println!("{whole} whole, {refused} refused by Windows");
    }

    /// The same with a reading of ours: this one has to end the program.
    #[test]
    #[ignore = "it ends the program"]
    fn review_a_reading_of_ours() {
        let mut guarded = Guarded::new();
        let held = guarded.holds(&[1, 2, 3, 4]);
        println!("the last byte is {}", held[3]);
        // SAFETY: none: this is what is tried.
        let beyond = unsafe { std::ptr::read_volatile(held.as_ptr().add(4)) };
        println!("one more was read: {beyond}");
    }
}
