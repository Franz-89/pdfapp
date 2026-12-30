//! The two controls of Windows against our layout.
use pdfapp_page::{FontId, Fonts};
use typing_trial::cases::{self, CASES, PARAGRAPH, ZOOMS};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::LoadLibraryW;
use windows::Win32::UI::Controls::RichEdit::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

/// Only for this program: nothing is installed.
pub fn add_font() {
    let file = FontId::default().file();
    let mut count = 0;
    unsafe { AddFontMemResourceEx(file.as_ptr().cast(), file.len() as u32, None, &mut count) };
    assert_eq!(count, 1);
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub fn control(
    parent: Option<HWND>,
    rich: bool,
    text: &str,
    size: f64,
    width: f64,
    height: i32,
    kern: bool,
) -> HWND {
    unsafe {
        LoadLibraryW(w!("msftedit.dll")).unwrap();
        let class = if rich { w!("RICHEDIT50W") } else { w!("EDIT") };
        let style = WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL) as u32)
            | if parent.is_some() {
                WS_CHILD | WS_VISIBLE
            } else {
                WS_POPUP
            };
        let width = width.ceil() as i32;
        let c = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!(""),
            style,
            20,
            20,
            width,
            height,
            parent,
            None,
            None,
            None,
        )
        .unwrap();
        let all = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        if rich {
            SendMessageW(
                c,
                EM_SETTEXTMODE,
                Some(WPARAM(TM_PLAINTEXT.0 as usize)),
                None,
            );
            let mut f = CHARFORMAT2W::default();
            f.Base.cbSize = size_of::<CHARFORMAT2W>() as u32;
            f.Base.dwMask =
                CFM_FACE | CFM_SIZE | CFM_BOLD | if kern { CFM_KERNING } else { CFM_MASK(0) };
            f.Base.yHeight = (size * 15.0).round() as i32;
            f.wKerning = 1;
            for (to, from) in f
                .Base
                .szFaceName
                .iter_mut()
                .zip("Liberation Sans".encode_utf16())
            {
                *to = from
            }
            SendMessageW(
                c,
                EM_SETCHARFORMAT,
                Some(WPARAM(SCF_DEFAULT as usize)),
                Some(LPARAM((&raw const f) as isize)),
            );
            SendMessageW(
                c,
                EM_SETCHARFORMAT,
                Some(WPARAM(SCF_ALL as usize)),
                Some(LPARAM((&raw const f) as isize)),
            );
        } else {
            let font = CreateFontW(
                -(size.round() as i32),
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_TT_ONLY_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                w!("Liberation Sans"),
            );
            SendMessageW(
                c,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(0)),
            );
            SendMessageW(
                c,
                EM_SETMARGINS,
                Some(WPARAM((EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize)),
                Some(LPARAM(0)),
            );
        }
        SendMessageW(
            c,
            EM_SETRECT,
            Some(WPARAM(0)),
            Some(LPARAM((&raw const all) as isize)),
        );
        let text = wide(&text.replace('\n', "\r\n"));
        SetWindowTextW(c, PCWSTR(text.as_ptr())).unwrap();
        c
    }
}

/// The start of every line, counting an end of line as one character.
fn starts(c: HWND, rich: bool, text: &str) -> Vec<usize> {
    let count = unsafe { SendMessageW(c, EM_GETLINECOUNT, None, None) }.0 as usize;
    (0..count)
        .map(|n| {
            let at = unsafe { SendMessageW(c, EM_LINEINDEX, Some(WPARAM(n)), None) }.0 as usize;
            if rich {
                at
            } else {
                let units: Vec<u16> = text.replace('\n', "\r\n").encode_utf16().take(at).collect();
                at - units.iter().filter(|&&u| u == 13).count()
            }
        })
        .collect()
}

fn place(c: HWND, rich: bool, at: usize) -> Option<(f64, f64)> {
    unsafe {
        if rich {
            let mut p = POINTL::default();
            SendMessageW(
                c,
                EM_POSFROMCHAR,
                Some(WPARAM((&raw mut p) as usize)),
                Some(LPARAM(at as isize)),
            );
            Some((p.x.into(), p.y.into()))
        } else {
            let p = SendMessageW(c, EM_POSFROMCHAR, Some(WPARAM(at)), None).0;
            (p != -1).then(|| (f64::from(p as i16), f64::from((p >> 16) as i16)))
        }
    }
}

pub fn run() {
    add_font();
    let fonts = Fonts::new();
    println!(
        "== positions: greatest move of a letter across/down in pixels; * lines divided elsewhere (50, 100, 133, 200, 400%)"
    );
    for (name, rich, kern) in [
        ("EDIT", false, false),
        ("RichEdit", true, false),
        ("RichEdit kerning on", true, true),
    ] {
        for &(case, text, size, width) in CASES {
            let ours = cases::lay(&fonts, text, size, width);
            let width = if width == 0.0 { ours.width } else { width };
            let mut cells = Vec::new();
            for z in ZOOMS {
                let c = control(None, rich, text, size * z, width * z, 3000, kern);
                let theirs = starts(c, rich, text);
                let same = theirs == cases::starts(text, &ours);
                let (mut dx, mut dy) = (0.0f64, 0.0f64);
                let first = place(c, rich, 0).unwrap_or_default();
                for (n, line) in ours.lines.iter().enumerate() {
                    for g in &line.glyphs {
                        let at = text[..g.text.start].encode_utf16().count();
                        if g.text.is_empty() || theirs.partition_point(|&s| s <= at) != n + 1 {
                            continue;
                        }
                        let extra = if rich {
                            0
                        } else {
                            text[..g.text.start].matches('\n').count()
                        };
                        let Some(p) = place(c, rich, at + extra) else {
                            continue;
                        };
                        dx = dx.max((p.0 - first.0 - g.at.x * z).abs());
                        dy = dy.max((p.1 - first.1 - line.top * z).abs());
                    }
                }
                cells.push(format!("{dx:.1}/{dy:.1}{}", if same { "" } else { "*" }));
                unsafe { DestroyWindow(c).unwrap() };
            }
            println!("{name} | {case} | {}", cells.join(" | "));
        }
        for z in ZOOMS {
            let (mut other, mut count) = (0, 0);
            for width in (60..400).step_by(2) {
                let ours = cases::starts(
                    PARAGRAPH,
                    &cases::lay(&fonts, PARAGRAPH, 11.0, f64::from(width)),
                );
                let c = control(
                    None,
                    rich,
                    PARAGRAPH,
                    11.0 * z,
                    f64::from(width) * z,
                    3000,
                    kern,
                );
                let theirs = starts(c, rich, PARAGRAPH);
                unsafe { DestroyWindow(c).unwrap() };
                other += u32::from(ours != theirs);
                count += u32::from(ours.len() != theirs.len());
            }
            println!(
                "sweep {name} zoom {z}: {other} of 170 widths wrap elsewhere, {count} with another number of lines"
            );
        }
    }
}
