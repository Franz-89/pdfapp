mod measure;
mod page;
use gtk::prelude::*;
use gtk::{glib, graphene, gsk};

fn main() {
    gtk::init().unwrap();
    let mode = std::env::args().nth(1).unwrap();
    let turn: f64 = std::env::args().nth(2).map_or(0.0, |t| t.parse().unwrap());
    // Only for this program: nothing is installed.
    let map = pangocairo_map();
    for f in ["Regular", "Bold"] {
        map.add_font_file(format!(
            "/src/crates/pdfapp-page/fonts/LiberationSans-{f}.ttf"
        ))
        .unwrap();
    }
    let window = gtk::Window::builder()
        .title("trial")
        .default_width(500)
        .default_height(500)
        .build();
    let run = glib::MainLoop::new(None, false);
    match mode.as_str() {
        "measure" => {
            measure::run(&window);
            return;
        }
        "A" => {
            let v = measure::view("", 24.0, 400.0);
            v.set_accessible_role(gtk::AccessibleRole::TextBox);
            let fixed = gtk::Fixed::new();
            fixed.put(&v, 0.0, 0.0);
            let move_to = graphene::Point::new(if turn == 0.0 { 20.0 } else { 250.0 }, 20.0);
            fixed.set_child_transform(
                &v,
                Some(
                    &gsk::Transform::new()
                        .translate(&move_to)
                        .rotate(turn as f32),
                ),
            );
            let say = |b: &gtk::TextBuffer| {
                let s = b.selection_bounds().map(|(a, b)| (a.offset(), b.offset()));
                println!(
                    "{:?} sel {:?} caret {}",
                    b.text(&b.start_iter(), &b.end_iter(), true),
                    s,
                    b.cursor_position()
                );
            };
            v.buffer().connect_changed(say);
            v.buffer().connect_mark_set(move |b, _, m| {
                if m.name().is_some() {
                    say(b)
                }
            });
            v.connect_preedit_changed(|_, s| println!("preedit {s:?}"));
            window.set_child(Some(&fixed));
            v.grab_focus();
        }
        _ => {
            let p = page::Page::new(turn);
            window.set_child(Some(&p));
            p.grab_focus();
        }
    }
    window.present();
    run.run();
}

fn pangocairo_map() -> pango::FontMap {
    gtk::Label::new(None).pango_context().font_map().unwrap()
}
