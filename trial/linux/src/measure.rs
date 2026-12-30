use gtk::prelude::*;
use pdfapp_page::Fonts;
use typing_trial::cases::{self, CASES, PARAGRAPH, ZOOMS};

fn layout(view: &gtk::TextView, text: &str, size: f64, width: f64) -> pango::Layout {
    let l = view.create_pango_layout(Some(text));
    let mut d = pango::FontDescription::new();
    d.set_family("Liberation Sans");
    d.set_absolute_size(size * f64::from(pango::SCALE));
    l.set_font_description(Some(&d));
    l.set_wrap(pango::WrapMode::WordChar);
    if width > 0.0 {
        l.set_width((width * f64::from(pango::SCALE)).round() as i32);
    }
    l
}

pub fn view(text: &str, size: f64, width: f64) -> gtk::TextView {
    let v = gtk::TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .build();
    let css = gtk::CssProvider::new();
    css.load_from_string(&format!("textview.trial, textview.trial text {{ font-family: 'Liberation Sans'; font-size: {size}px; background: white; color: black; }}"));
    gtk::style_context_add_provider_for_display(&gtk::gdk::Display::default().unwrap(), &css, 900);
    v.add_css_class("trial");
    v.buffer().set_text(text);
    v.set_size_request(width.ceil() as i32, 100);
    v
}

/// The start of every line of the control itself.
fn control_starts(v: &gtk::TextView) -> Vec<usize> {
    let b = v.buffer();
    let mut at = b.start_iter();
    let mut all = vec![0];
    while v.forward_display_line(&mut at) {
        all.push(at.offset() as usize);
    }
    all
}

pub fn run(window: &gtk::Window) {
    let fonts = Fonts::new();
    let probe = gtk::TextView::new();
    window.set_child(Some(&probe));
    let c = probe.pango_context();
    println!(
        "round glyph positions {} hint metrics {:?}",
        c.is_round_glyph_positions(),
        gtk::Settings::default().unwrap().is_gtk_hint_font_metrics()
    );
    println!(
        "== positions: greatest move of a letter across/down in pixels; * lines divided elsewhere"
    );
    for &(name, text, size, width) in CASES {
        let ours = cases::lay(&fonts, text, size, width);
        let width = if width == 0.0 { ours.width } else { width };
        let mut cells = Vec::new();
        for z in ZOOMS {
            let l = layout(&probe, text, size * z, width * z);
            let unit = f64::from(pango::SCALE);
            let starts: Vec<usize> = l.lines().iter().map(|l| l.start_index() as usize).collect();
            let (mut dx, mut dy) = (0.0f64, 0.0f64);
            for (n, line) in ours.lines.iter().enumerate() {
                let Some(theirs) = l.line_readonly(n as i32) else {
                    continue;
                };
                let (from, to) = (
                    theirs.start_index() as usize,
                    (theirs.start_index() + theirs.length()) as usize,
                );
                for g in &line.glyphs {
                    if (from..to).contains(&g.text.start) && !g.text.is_empty() {
                        let x = f64::from(theirs.index_to_x(g.text.start as i32, false)) / unit;
                        dx = dx.max((x - g.at.x * z).abs());
                    }
                }
            }
            let mut i = l.iter();
            for line in &ours.lines {
                dy = dy.max((f64::from(i.baseline()) / unit - line.baseline * z).abs());
                if !i.next_line() {
                    break;
                }
            }
            let same = starts == ours.lines.iter().map(|l| l.text.start).collect::<Vec<_>>();
            cells.push(format!("{dx:.2}/{dy:.1}{}", if same { "" } else { "*" }));
        }
        println!("Pango | {name} | {}", cells.join(" | "));
    }
    for z in ZOOMS {
        let (mut other, mut count) = (0, 0);
        let mut example = String::new();
        for width in 60..400 {
            let ours: Vec<usize> = cases::lay(&fonts, PARAGRAPH, 11.0, f64::from(width))
                .lines
                .iter()
                .map(|l| l.text.start)
                .collect();
            let l = layout(&probe, PARAGRAPH, 11.0 * z, f64::from(width) * z);
            let theirs: Vec<usize> = l.lines().iter().map(|l| l.start_index() as usize).collect();
            if ours != theirs {
                other += 1;
                count += usize::from(ours.len() != theirs.len());
                if example.is_empty() {
                    let (a, b) = theirs.iter().zip(&ours).find(|(a, b)| a != b).unwrap();
                    let at = |i: usize| {
                        format!(
                            "{}|{}",
                            PARAGRAPH[..i]
                                .chars()
                                .rev()
                                .take(8)
                                .collect::<Vec<_>>()
                                .iter()
                                .rev()
                                .collect::<String>(),
                            PARAGRAPH[i..].chars().take(8).collect::<String>()
                        )
                    };
                    example = format!("width {width}: system {} ours {}", at(*a), at(*b));
                }
            }
        }
        println!(
            "sweep zoom {z}: {other} of 340 widths wrap elsewhere, {count} with another number of lines. {example}"
        );
    }
    // The control itself, in case it does not do what Pango alone does.
    for z in [1.0, 1.0, 1.33, 2.0, 4.0] {
        let v = view(PARAGRAPH, 11.0 * z, 220.0 * z);
        let fixed = gtk::Fixed::new();
        fixed.put(&v, 0.0, 0.0);
        window.set_child(Some(&fixed));
        window.present();
        let c = gtk::glib::MainContext::default();
        let end = std::time::Instant::now() + std::time::Duration::from_millis(600);
        while std::time::Instant::now() < end {
            c.iteration(false);
        }
        let chars = |i: usize| PARAGRAPH[..i].chars().count();
        let pango: Vec<usize> = layout(&probe, PARAGRAPH, 11.0 * z, f64::from(v.width()))
            .lines()
            .iter()
            .map(|l| chars(l.start_index() as usize))
            .collect();
        println!(
            "control zoom {z}: width {} wraps as Pango {}, as ours {}",
            v.width(),
            control_starts(&v) == pango,
            control_starts(&v)
                == cases::lay(&fonts, PARAGRAPH, 11.0, 220.0)
                    .lines
                    .iter()
                    .map(|l| chars(l.text.start))
                    .collect::<Vec<_>>()
        );
    }
}
