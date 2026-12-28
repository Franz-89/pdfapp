//! Trials of the review.
use pdfapp_core::OptionValue;

use super::bench::{ALT_SHIFT, CTRL, NONE, SHIFT, Window, place};
use super::*;
use crate::ui::{Point, point};

impl Window {
    fn at(&self, place: usize) -> Id {
        let tile = self.home.desk.page_tiles()[place];
        Id::of_cell(&PAGES.into(), tile.id.0)
    }
    fn mid(&self, place: usize) -> Point {
        self.view.item(&self.at(place)).unwrap().rect.center()
    }
    fn picked(&self) -> Vec<usize> {
        let ids = self.view.chosen_ids(&PAGES.into());
        ids.iter()
            .map(|id| self.view.place_in_grid(id).unwrap().1)
            .collect()
    }
    fn now(&self) -> Vec<u32> {
        self.home
            .desk
            .page_tiles()
            .iter()
            .map(|t| t.page + 1)
            .collect()
    }
    fn typed_range(&self) -> String {
        let options = self.home.desk.options();
        let one = options
            .iter()
            .find(|o| o.key == "pages" || o.key == "ranges");
        match &one.unwrap().value {
            OptionValue::Text(t) => t.clone(),
            o => panic!("{o:?}"),
        }
    }
}

fn tool(name: &str, tool: &str) -> Window {
    let mut w = Window::new(&[name]);
    let id = format!("tool.{tool}");
    w.view.set_focus(&id.as_str().into());
    w.press(&id);
    w
}

#[test]
fn r1_enter_on_a_page() {
    for t in ["organize", "extract", "split", "rotate"] {
        for at in 0..4 {
            let mut w = tool("6 a.pdf", t);
            w.view.set_focus(&w.at(at));
            w.tasks.clear();
            w.key(Key::Enter);
            let opened: Vec<&Task> = w
                .tasks
                .iter()
                .filter(|t| matches!(t, Task::Open(_)))
                .collect();
            println!("R1 {t}: Enter on page {} -> {opened:?}", at + 1);
        }
    }
    let mut w = Window::new(&["3 a.pdf", "3 b.pdf"]);
    w.press("tool.organize");
    for at in 0..6 {
        w.view.set_focus(&w.at(at));
        w.tasks.clear();
        w.key(Key::Enter);
        println!("R1 two files, page {}: {:?}", at + 1, w.tasks);
    }
    // a locked file of another number
    w.home.desk.page_tiles();
}

#[test]
fn r2_the_document_changes_under_a_drag() {
    let mut w = tool("8 a.pdf", "organize");
    // delete page 1 so ids and places differ
    w.view.set_focus(&w.at(0));
    let a = w.mid(0);
    w.click(a, false);
    w.pressing(ShortcutKey::Delete, NONE);
    let from = w.mid(0); // page 2 of the file, id 1
    let to = w.mid(3);
    w.view.pointer_down(from, NONE);
    w.settle();
    w.view.pointer_moved(point(to.x + 30.0, to.y), NONE);
    w.settle();
    // the file is written again by another program
    std::fs::write(
        w.folder.path().join("8 a.pdf"),
        "count:7 another content, longer",
    )
    .unwrap();
    w.does(Event::CameToFront);
    println!(
        "R2 after the change {:?} dragging {}",
        w.now(),
        w.view.is_dragging()
    );
    w.view.pointer_up(point(to.x + 30.0, to.y), NONE);
    w.settle();
    println!(
        "R2 dropped {:?} undo {:?}",
        w.now(),
        w.home.desk.undo_name()
    );
}

#[test]
fn r3_pages_arrive_under_a_drag() {
    let mut w = tool("8 a.pdf", "organize");
    let (from, to) = (w.mid(0), w.mid(5));
    w.view.pointer_down(from, NONE);
    w.settle();
    w.view.pointer_moved(point(to.x + 30.0, to.y), NONE);
    w.settle();
    let other = place(&w.folder, "3 b.pdf");
    w.does(Event::Dropped(vec![other], Some(0)));
    println!(
        "R3 inserted {:?} dragging {}",
        w.now(),
        w.view.is_dragging()
    );
    w.view.pointer_up(point(to.x + 30.0, to.y), NONE);
    w.settle();
    println!("R3 dropped {:?}", w.now());
    // Keys while dragging
    let mut w = tool("8 a.pdf", "organize");
    let (from, to) = (w.mid(0), w.mid(5));
    w.view.pointer_down(from, NONE);
    w.settle();
    w.view.pointer_moved(point(to.x + 30.0, to.y), NONE);
    w.settle();
    w.pressing(ShortcutKey::Delete, NONE);
    println!(
        "R3 deleted under drag {:?} dragging {} chosen {:?}",
        w.now(),
        w.view.is_dragging(),
        w.picked()
    );
    w.view.pointer_up(point(to.x + 30.0, to.y), NONE);
    w.settle();
    println!("R3 then dropped {:?} chosen {:?}", w.now(), w.picked());
}

#[test]
fn r4_a_click_beside_the_pages() {
    for (t, typed) in [
        ("extract", "5, 1-2"),
        ("split", "1-2, 3-5"),
        ("rotate", "2"),
    ] {
        let mut w = tool("6 a.pdf", t);
        let key = if t == "split" {
            "option.ranges"
        } else {
            "option.pages"
        };
        w.does(Event::Edited(key.into(), typed.into()));
        let last = w.view.item(&w.at(5)).unwrap().rect;
        let at = point(last.center().x, last.bottom() + 40.0);
        w.click(at, false);
        println!(
            "R4 {t}: {typed:?} -> {:?} undo {:?}",
            w.typed_range(),
            w.home.desk.undo_name()
        );
        let files = w.files().len();
        w.pressing(ShortcutKey::Letter('Z'), CTRL);
        println!(
            "R4 {t}: after Ctrl+Z files {} -> {}, range?",
            files,
            w.files().len()
        );
    }
}

#[test]
fn r5_space_right_after_a_click() {
    let mut w = tool("6 a.pdf", "organize");
    // tool chosen: the keyboard jumped. The person clicks a page and uses the keyboard at once.
    let at = w.mid(2);
    w.click(at, false);
    println!("R5 clicked {:?} sudden {}", w.picked(), w.view.is_sudden());
    w.key_at_once(Key::Space, CTRL);
    println!("R5 ctrl+space at once {:?}", w.picked());
    // Undo after deleting everything
    w.pressing(ShortcutKey::Letter('A'), CTRL);
    w.pressing(ShortcutKey::Delete, NONE);
    w.pressing(ShortcutKey::Letter('Z'), CTRL);
    println!("R5 undo of all: sudden {}", w.view.is_sudden());
}

#[test]
fn r6_escape_in_a_rectangle() {
    let mut w = tool("8 a.pdf", "extract");
    w.does(Event::Edited("option.pages".into(), "7".into()));
    let (a, b) = (w.mid(0), w.mid(2));
    w.view.pointer_down(a, NONE);
    w.settle();
    w.view.pointer_moved(b, NONE);
    w.settle();
    let mid = w.typed_range();
    let took = w.view.pointer_cancelled();
    w.settle();
    println!("R6 {mid} cancelled {took} -> {}", w.typed_range());
}

#[test]
fn r7_drop_outside() {
    let mut w = tool("8 a.pdf", "organize");
    let from = w.mid(0);
    for to in [
        point(900.0, from.y),
        point(-200.0, from.y + 400.0),
        point(300.0, -300.0),
        point(300.0, 3000.0),
    ] {
        w.view.pointer_down(w.mid(0), NONE);
        w.settle();
        w.view.pointer_moved(to, NONE);
        w.settle();
        w.view.pointer_up(to, NONE);
        w.settle();
        println!("R7 left at {to:?}: {:?}", w.now());
        while w.home.desk.undo_name().is_some_and(|n| n.contains("ove")) {
            w.pressing(ShortcutKey::Letter('Z'), CTRL);
        }
    }
}

#[test]
fn r8_the_tool_again_and_another_file() {
    // Keys of a page and the numbers of files: Enter while another file is locked, etc.
    let mut w = tool("6 a.pdf", "extract");
    w.does(Event::Edited("option.pages".into(), "2-3".into()));
    std::fs::write(
        w.folder.path().join("6 a.pdf"),
        "count:5 another content, longer",
    )
    .unwrap();
    w.does(Event::CameToFront);
    println!(
        "R8 range after the file changed {:?} {:?}",
        w.typed_range(),
        w.picked()
    );
    w.press("back");
    w.press("tool.split");
    println!(
        "R8 split after extract {:?} focus {:?}",
        w.typed_range(),
        w.view.focus()
    );
    let handed = place(&w.folder, "2 b.pdf");
    w.does(Event::Handed(vec![handed]));
    println!(
        "R8 handed: files {:?} pages shown {}",
        w.files(),
        w.home.desk.shows_pages()
    );
}

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n.max(1)
    }
}

type P = (String, u32, u16, u32);

fn check(w: &Window, model: &[P], what: &str) {
    let desk = &w.home.desk;
    let tiles = desk.page_tiles();
    let seen: Vec<(String, u32)> = tiles
        .iter()
        .map(|t| (desk.file(t.file).unwrap().name, t.page))
        .collect();
    let want: Vec<(String, u32)> = model.iter().map(|p| (p.0.clone(), p.1)).collect();
    assert_eq!(seen, want, "{what}");
    let mut drawn = 0;
    for (at, p) in model.iter().enumerate() {
        let id = w.at(at);
        let Some(item) = w.view.item(&id) else {
            continue;
        };
        let element = item.element().unwrap();
        let Content::Page(page) = element.content() else {
            panic!()
        };
        assert_eq!(page.number, (at + 1).to_string(), "{what}");
        assert_eq!(page.sheet.angle, p.2, "{what} angle of {at}");
        assert_eq!(page.is_selected, w.picked().contains(&at), "{what}");
        if let Some(picture) = &page.sheet.picture {
            assert_eq!(
                picture.0.rgba[0], p.1 as u8,
                "{what}: another picture at {at}"
            );
            drawn += 1;
        }
        let label = element.name();
        assert!(label.starts_with(&format!("Page {}", at + 1)), "{label}");
        assert_eq!(label.contains("rotated"), p.2 != 0, "{what} {label}");
    }
    if !model.is_empty() {
        assert!(drawn > 0, "{what}: nothing drawn");
        assert!(w.view.focus().is_some(), "{what}: no focus");
    }
}

#[test]
fn r9_random() {
    let rounds: u64 = std::env::var("ROUNDS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(60);
    let mut kinds = std::collections::BTreeMap::new();
    for seed in 1..=rounds {
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let start = 3 + r.below(40);
        let name = format!("{start} a.pdf");
        let mut w = tool(&name, "organize");
        let mut next = start as u32;
        let first: Vec<P> = (0..start as u32).map(|p| (name.clone(), p, 0, p)).collect();
        let mut model = first.clone();
        let mut past: Vec<Vec<P>> = Vec::new();
        let mut future: Vec<Vec<P>> = Vec::new();
        for step in 0..60 {
            let sel = w.picked();
            let has = !sel.is_empty();
            let mut new = model.clone();
            let mut edited = true;
            let kind;
            match r.below(16) {
                0..=2 => {
                    edited = false;
                    kind = "click";
                    if !model.is_empty() {
                        let at = r.below(model.len());
                        w.view.show_element(&w.at(at));
                        w.settle();
                        let held = [NONE, CTRL, SHIFT][r.below(3)];
                        let to = w.mid(at);
                        w.view.pointer_down(to, held);
                        w.settle();
                        w.view.pointer_up(to, held);
                        w.settle();
                    }
                }
                3 => {
                    kind = "right";
                    w.pressing(ShortcutKey::Letter('R'), CTRL);
                    for &at in &sel {
                        new[at].2 = (new[at].2 + 90) % 360;
                    }
                }
                4 => {
                    kind = "left";
                    w.pressing(ShortcutKey::Letter('L'), CTRL);
                    for &at in &sel {
                        new[at].2 = (new[at].2 + 270) % 360;
                    }
                }
                5 if sel.len() < 20 => {
                    kind = "duplicate";
                    w.pressing(ShortcutKey::Letter('D'), CTRL);
                    if has {
                        let copies: Vec<P> = sel
                            .iter()
                            .map(|&at| {
                                next += 1;
                                (model[at].0.clone(), model[at].1, model[at].2, next)
                            })
                            .collect();
                        let to = sel.last().unwrap() + 1;
                        new.splice(to..to, copies);
                    }
                }
                6 if sel.len() < 8 => {
                    kind = "delete";
                    w.pressing(ShortcutKey::Delete, NONE);
                    let mut at = 0;
                    new.retain(|_| {
                        at += 1;
                        !sel.contains(&(at - 1))
                    });
                }
                7 | 8 => {
                    kind = "shift";
                    let keys = [
                        (ShortcutKey::Left, -1),
                        (ShortcutKey::Right, 1),
                        (ShortcutKey::Home, -10000),
                        (ShortcutKey::End, 10000),
                    ];
                    let (key, by) = keys[r.below(4)];
                    w.pressing(key, ALT_SHIFT);
                    if has {
                        let to = if by > 0 {
                            (*sel.last().unwrap() as isize + 1 + by).min(model.len() as isize)
                        } else {
                            (sel[0] as isize + by).max(0)
                        };
                        new = moved(&model, &sel, to as usize);
                    }
                }
                9 | 10 if !model.is_empty() => {
                    kind = "drag";
                    let from = r.below(model.len());
                    w.view.show_element(&w.at(from));
                    w.settle();
                    let copy = r.below(3) == 0;
                    let held = if copy { CTRL } else { NONE };
                    let moving: Vec<usize> = if sel.contains(&from) {
                        sel.clone()
                    } else {
                        vec![from]
                    };
                    let a = w.mid(from);
                    w.view.pointer_down(a, NONE);
                    w.settle();
                    // Somewhere in sight.
                    let seen: Vec<usize> = (0..model.len())
                        .filter(|&at| {
                            w.view
                                .item(&w.at(at))
                                .is_some_and(|i| i.visible().height > 60.0)
                        })
                        .collect();
                    let to = seen[r.below(seen.len())];
                    let after = r.below(2) == 1;
                    let v = w.view.item(&w.at(to)).unwrap().visible().center();
                    let x = v.x + if after { 25.0 } else { -25.0 };
                    let far = (x - a.x).abs().max((v.y - a.y).abs()) >= 5.0;
                    w.view
                        .pointer_moved(point((a.x + x) / 2.0, (a.y + v.y) / 2.0), held);
                    w.settle();
                    w.view.pointer_moved(point(x, v.y), held);
                    w.settle();
                    w.view.pointer_up(point(x, v.y), held);
                    w.settle();
                    assert!(far);
                    let pos = to + usize::from(after);
                    if copy {
                        let copies: Vec<P> = moving
                            .iter()
                            .map(|&at| {
                                next += 1;
                                (model[at].0.clone(), model[at].1, model[at].2, next)
                            })
                            .collect();
                        new.splice(pos..pos, copies);
                    } else {
                        new = moved(&model, &moving, pos);
                    }
                }
                11 if model.len() < 150 => {
                    kind = "insert";
                    let mut count = 1 + r.below(3);
                    let names = [
                        format!("{count} b{step}.pdf"),
                        format!("locked {count} c{step}.pdf"),
                        format!("broken {count} d.pdf"),
                    ];
                    let name = &names[r.below(3)];
                    let file = place(&w.folder, name);
                    let pos = r.below(model.len() + 2);
                    let position = (pos <= model.len()).then_some(pos);
                    w.does(Event::Dropped(vec![file], position));
                    let mut taken = !name.starts_with("broken");
                    if name.starts_with("locked") {
                        count = 3;
                    }
                    if name.starts_with("locked") {
                        assert!(w.home.dialog.is_some());
                        if r.below(3) == 0 {
                            w.does(Event::Pressing(Shortcut {
                                key: ShortcutKey::Escape,
                                held: NONE,
                                in_field: true,
                            }));
                            taken = false;
                        } else {
                            w.does(Event::PasswordEdited(
                                "dialog.password".into(),
                                pdfapp_core::Secret::new("right"),
                            ));
                            w.does(Event::Submitted("dialog.password".into()));
                        }
                        assert!(w.home.dialog.is_none());
                    }
                    if taken {
                        let pages: Vec<P> = (0..count as u32)
                            .map(|p| {
                                next += 1;
                                (name.clone(), p, 0, next)
                            })
                            .collect();
                        let to = position.unwrap_or(model.len());
                        new.splice(to..to, pages);
                    }
                    w.home.toast = None;
                }
                12 | 13 => {
                    kind = "undo";
                    edited = false;
                    w.pressing(ShortcutKey::Letter('Z'), CTRL);
                    if let Some(old) = past.pop() {
                        future.push(std::mem::replace(&mut model, old));
                    }
                }
                14 => {
                    kind = "redo";
                    edited = false;
                    w.pressing(ShortcutKey::Letter('Y'), CTRL);
                    if let Some(old) = future.pop() {
                        past.push(std::mem::replace(&mut model, old));
                    }
                }
                _ => {
                    if r.below(4) == 0 {
                        kind = "reset";
                        if w.element("pages.do.reset").unwrap().is_enabled() {
                            w.press("pages.do.reset");
                        }
                        new = first.clone();
                    } else {
                        kind = "zoom";
                        edited = false;
                        let to = 84 + r.below(330);
                        w.does(Event::Slid("pages.size".into(), to as f32));
                    }
                }
            }
            if edited && new != model {
                past.push(std::mem::replace(&mut model, new));
                future.clear();
            }
            *kinds.entry(kind).or_insert(0) += 1;
            check(&w, &model, &format!("seed {seed} step {step} {kind}"));
        }
        // What is saved.
        if model.is_empty() || !w.element("start").unwrap().is_enabled() {
            continue;
        }
        w.press("start");
        if w.engine.job.lock().unwrap().is_none() {
            let notes: Vec<String> = w
                .home
                .desk
                .notes()
                .iter()
                .map(|n| n.message.clone())
                .collect();
            println!(
                "R9 seed {seed} stage {:?} notes {notes:?} dialog {} pages {}",
                w.home.desk.stage(),
                w.home.dialog.is_some(),
                model.len()
            );
            w.settle();
        }
        let (job, _) = w
            .engine
            .job
            .lock()
            .unwrap()
            .take()
            .unwrap_or_else(|| panic!("no job {seed}"));
        let OptionValue::Pages(pages) = job.options.get("pages").unwrap() else {
            panic!()
        };
        let made: Vec<(String, u32, u16)> = pages
            .iter()
            .map(|p| {
                let input = &job.inputs[p.source as usize];
                let name = input
                    .path
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                (name, p.page, p.rotate)
            })
            .collect();
        let want: Vec<(String, u32, u16)> = model.iter().map(|p| (p.0.clone(), p.1, p.2)).collect();
        assert_eq!(made, want, "seed {seed}: saved");
        *kinds.entry("saved").or_insert(0) += 1;
    }
    println!("R9 {kinds:?}");
}

fn moved(all: &[P], which: &[usize], to: usize) -> Vec<P> {
    let part = |range: std::ops::Range<usize>| {
        range
            .filter(|at| !which.contains(at))
            .map(|at| all[at].clone())
            .collect::<Vec<P>>()
    };
    let to = to.min(all.len());
    let mut new = part(0..to);
    new.extend(which.iter().map(|&at| all[at].clone()));
    new.extend(part(to..all.len()));
    new
}
