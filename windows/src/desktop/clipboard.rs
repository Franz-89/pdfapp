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
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardOwner,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::core::{Error, HSTRING, Result, w};

use super::Shell;
use crate::ui::{Copied, Event, Pasted};

const TEXT: u32 = CF_UNICODETEXT.0 as u32;
const IMAGE: u32 = CF_DIB.0 as u32;
const FILES: u32 = CF_HDROP.0 as u32;

/// The clipboard is of the whole computer: it is given back at the end.
struct Open;

impl Open {
    /// Another program can have it for a moment.
    fn of(shell: &Shell) -> Option<Open> {
        const TIMES: usize = 10;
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

/// A text as the clipboard has it, until its zero.
fn text_of(bytes: &[u8]) -> String {
    let units = bytes.as_chunks::<2>().0.iter();
    let units = units.map(|pair| u16::from_le_bytes(*pair));
    let units: Vec<u16> = units.take_while(|unit| *unit != 0).collect();
    String::from_utf16_lossy(&units)
}

impl Shell {
    pub(super) fn copy(&self, copied: Copied) {
        let Some(_open) = Open::of(self) else {
            return;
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
                return;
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
        if has_text {
            let _ = put(TEXT, &text);
        }
        self.copied.replace(Some(copied));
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
                written(bitmap.width, bitmap.height, &bitmap.rgba)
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
            if let Some(bytes) = has(png()).then(|| take(png())).flatten() {
                self.inbox.send(Event::Pasted(Pasted::Image(bytes)));
                return;
            }
            if let Some(bytes) = has(IMAGE).then(|| take(IMAGE)).flatten() {
                let inbox = self.inbox.clone();
                std::thread::spawn(move || {
                    if let Some(image) = png_of(&bytes) {
                        inbox.send(Event::Pasted(Pasted::Image(image)));
                    }
                });
                return;
            }
            let files = has(FILES).then(files).unwrap_or_default();
            if !files.is_empty() {
                self.inbox.send(Event::Pasted(Pasted::Files(files)));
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
fn written(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(rgba).ok()?;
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

/// Where the pixels start in an image of the clipboard, after its header and its colours.
fn start_of_pixels(header: &BITMAPINFOHEADER) -> usize {
    const OLD_HEADER: u32 = size_of::<BITMAPINFOHEADER>() as u32;
    let colors = match (header.biClrUsed, header.biBitCount) {
        (0, bits @ 1..=8) => 1 << bits,
        (used, _) => used as usize,
    };
    // The newer headers have the masks inside.
    let has_masks = header.biSize == OLD_HEADER && header.biCompression == BI_BITFIELDS.0;
    let masks = if has_masks { 12 } else { 0 };
    header.biSize as usize + masks + colors * 4
}

/// An image of the clipboard as a PNG. Windows itself reads it, whatever it is made of.
fn png_of(dib: &[u8]) -> Option<Vec<u8>> {
    /// More pixels than any screen or camera has.
    const MOST: i64 = 200_000_000;
    if dib.len() < size_of::<BITMAPINFOHEADER>() {
        return None;
    }
    // SAFETY: there are enough bytes, and any numbers are good. They may not be aligned.
    let known = unsafe { dib.as_ptr().cast::<BITMAPINFOHEADER>().read_unaligned() };
    let (width, height) = (known.biWidth, known.biHeight.checked_abs()?);
    let start = start_of_pixels(&known);
    let is_real = width > 0 && height > 0 && i64::from(width) * i64::from(height) <= MOST;
    let row = (width as usize).checked_mul(usize::from(known.biBitCount))?;
    let row = row.div_ceil(32) * 4;
    let is_packed = known.biCompression != BI_RGB.0 && known.biCompression != BI_BITFIELDS.0;
    let is_whole = is_packed || dib.len() >= start.checked_add(row * height as usize)?;
    if !is_real || !is_whole || start > dib.len() {
        return None;
    }
    let info = BITMAPINFO {
        bmiHeader: header(width, -height),
        ..Default::default()
    };
    // SAFETY: the pixels that are read are all there, checked above, and those that are written have
    // the size that is asked for. What is made is deleted.
    let mut pixels = unsafe {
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
            Some(dib[start..].as_ptr().cast()),
            dib.as_ptr().cast(),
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
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    written(width as u32, height as u32, &pixels)
}

#[cfg(test)]
mod tests {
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
        let decoder = png::Decoder::new(std::io::Cursor::new(png));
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
}
