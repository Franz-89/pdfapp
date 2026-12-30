//! A grid with more things than any document has pages, to see that it stays quick and that
//! assistive programs find all of it. `pdfapp-desktop --gallery-grid`, only in debug builds.

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use pdfapp_core::{Bitmap, Lang, texts};
use pdfapp_desk::PageLayout;

use crate::ui::{
    App, Dragging, Event, Grid, Id, Keys, Length, Moved, Node, Page, Shared, Sheet, Sheets,
    Surface, Sweep, TextStyle,
};

const COUNT: u32 = 5000;
/// As many different pages as the store on the graphics card has to let go of.
const PICTURES: u32 = 400;

pub struct GridGallery {
    lang: Lang,
    keys: Rc<Keys>,
    selected: Rc<BTreeSet<u32>>,
    pictures: Vec<Shared>,
    width: u32,
}

/// A page of one colour, with a darker band.
fn picture(number: u32) -> Shared {
    const WIDTH: u32 = 256;
    const HEIGHT: u32 = 362;
    let tint = [number * 37 % 90, number * 61 % 90, number * 17 % 90];
    let pixels = (0..HEIGHT).flat_map(|y| {
        let shade = if (40..70).contains(&y) { 60 } else { 0 };
        let color = tint.map(|part| (250 - part - shade) as u8);
        [color[0], color[1], color[2], 255].repeat(WIDTH as usize)
    });
    Shared(Arc::new(Bitmap {
        width: WIDTH,
        height: HEIGHT,
        rgba: pixels.collect(),
    }))
}

impl GridGallery {
    pub fn new(lang: Lang) -> GridGallery {
        GridGallery {
            lang,
            keys: Keys::new((0..COUNT).collect()),
            selected: Rc::default(),
            pictures: (0..PICTURES).map(picture).collect(),
            width: PageLayout::USUAL_WIDTH,
        }
    }

    fn label(&self, key: u32) -> String {
        texts::format(self.lang, "app.pages.label", &[&(key + 1).to_string()])
    }
}

impl App for GridGallery {
    fn title(&self) -> String {
        format!("{} --gallery-grid", pdfapp_core::APP_NAME)
    }

    fn view(&self) -> Node {
        let grid = Grid {
            keys: Rc::clone(&self.keys),
            selected: Rc::clone(&self.selected),
            sheets: Sheets::Pages {
                width: self.width,
                tallest: Some(1.414),
                has_details: true,
            },
            dragging: Dragging::Moves,
            plain_selects: true,
        };
        let count = self.selected.len().to_string();
        Node::column(vec![
            Node::text("grid.count", count, TextStyle::Body),
            Node::grid("grid", texts::get(self.lang, "app.group.pages"), grid),
        ])
        .on(Surface::Desk)
        .width(Length::Fill)
        .height(Length::Fill)
    }

    fn cell(&self, grid: &Id, index: usize) -> Option<Node> {
        let key = self.keys.at(index)?;
        let page = Page {
            sheet: Sheet {
                height_for_width: 1.414,
                angle: (key % 4 * 90) as u16,
                picture: Some(self.pictures[(key % PICTURES) as usize].clone()),
                symbol: None,
                marks: None,
            },
            number: (index + 1).to_string(),
            detail: Some(self.label(key)),
            has_details: true,
            tint: Some(key as usize / 7),
            is_selected: self.selected.contains(&key),
            hides_selection: false,
            is_left_out: key % 31 == 30,
        };
        let id = Id::of_cell(grid, key);
        Some(Node::page(id, self.label(key), page, Vec::new()))
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::Chosen(_, keys) | Event::Swept(_, Sweep::Goes(keys) | Sweep::GivenUp(keys)) => {
                self.selected = Rc::new(keys);
            }
            Event::Zoomed(_, steps) => {
                let widths = PageLayout::WIDTHS;
                let width = self.width.saturating_add_signed((steps * 12.0) as i32);
                self.width = width.clamp(*widths.start(), *widths.end());
            }
            Event::Moved(_, Moved { keys, to, .. }) => {
                let list = self.keys.list();
                let is_moved = |key: &&u32| keys.contains(key);
                let before = list[..to].iter().filter(|key| !is_moved(key));
                let moved = list.iter().filter(is_moved);
                let after = list[to..].iter().filter(|key| !is_moved(key));
                self.keys = Keys::new(before.chain(moved).chain(after).copied().collect());
            }
            _ => {}
        }
    }
}
