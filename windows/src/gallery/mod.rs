//! Every element in every state, in one window: to look at them, and to try them from the tests.
//! `pdfapp-desktop --gallery`, only in debug builds. The words are borrowed from the texts of
//! the app.

mod grid;

pub use grid::GridGallery;
use pdfapp_core::{Lang, Secret, ToolId, texts};

use crate::ui::palette::rgb;
use crate::ui::{
    Align, App, ButtonKind, Event, Icon, Length, Look, Mood, Node, Page, Picture, Sheet, Slider,
    Surface, TextStyle,
};

const COLUMN: f32 = 150.0;

pub struct Gallery {
    lang: Lang,
    checked: bool,
    side: usize,
    tool: usize,
    typed: String,
    done: f32,
    page: Option<usize>,
    capitals: String,
    /// How many things happened, and the last one.
    heard: (usize, String),
}

/// A page as it is among the others of its document.
fn page(id: String, change: impl Fn(&mut Page)) -> Node {
    let mut page = Page {
        sheet: Sheet {
            height_for_width: 1.0,
            angle: 0,
            picture: None,
            symbol: None,
            marks: None,
        },
        number: "12".to_owned(),
        detail: Some("Report · 3".to_owned()),
        has_details: true,
        tint: Some(1),
        is_selected: false,
        hides_selection: false,
        is_left_out: false,
    };
    change(&mut page);
    Node::page(id.clone().into(), id, page, Vec::new())
        .width(Length::Fixed(110.0))
        .height(Length::Fixed(150.0))
}

fn cut(id: String, is_made: bool) -> Node {
    Node::cut(id.clone(), id, is_made).height(Length::Fixed(90.0))
}

impl Gallery {
    pub fn new(lang: Lang) -> Gallery {
        Gallery {
            lang,
            checked: false,
            side: 0,
            tool: 0,
            typed: String::new(),
            done: 0.2,
            page: None,
            capitals: String::new(),
            heard: (0, String::new()),
        }
    }

    fn text(&self, key: &str) -> &'static str {
        texts::get(self.lang, key)
    }

    /// The same element as it is, under the pointer, pressed, with the keyboard, disabled.
    fn states(&self, id: &str, make: impl Fn(String) -> Node) -> Node {
        let normal = Look::default();
        let hovered = Look {
            hovered: true,
            ..normal
        };
        let looks = [
            Some(normal),
            Some(hovered),
            Some(Look {
                pressed: true,
                ..hovered
            }),
            Some(Look {
                focused: true,
                ..normal
            }),
            None,
        ];
        let cells = looks.into_iter().enumerate().map(|(index, look)| {
            let node = make(format!("{id}.{index}"));
            let node = match look {
                Some(look) => node.shown_as(look),
                None => node.enabled(false),
            };
            Node::column(vec![node]).width(Length::Fixed(COLUMN))
        });
        Node::line(cells.collect()).spacing(8.0)
    }

    fn drawn(&self) -> Node {
        let start = self.text("app.menu.start");
        let name = texts::tool_name(self.lang, ToolId::Rotate);
        let password = self.text("app.password");
        let button = |kind| move |id| Node::button(id, start, kind);
        let field = |id: &str, text: &str| {
            Node::edit(id, name, text)
                .hint(self.text("app.search"))
                .width(Length::Fixed(COLUMN * 1.5))
        };
        let tools = || {
            let name = |tool: &ToolId| texts::tool_name(self.lang, *tool).to_owned();
            [ToolId::Merge, ToolId::Split].iter().map(name).collect()
        };
        let combo = |id: &str| {
            Node::combo(id, self.text("app.tools"), tools(), Some(0))
                .width(Length::Fixed(COLUMN * 1.5))
        };
        let secret = |id: &str| {
            Node::password(id, password, Secret::new(""))
                .hint(password)
                .width(Length::Fixed(COLUMN * 1.5))
        };
        let sample = self.text("app.empty.any");
        Node::column(vec![
            Node::text("sample.subtitle", sample, TextStyle::Subtitle),
            Node::text("sample.strong", sample, TextStyle::Strong),
            Node::text("sample.body", sample, TextStyle::Body),
            Node::text("sample.secondary", sample, TextStyle::Body).secondary(),
            Node::text("sample.caption", sample, TextStyle::Caption).secondary(),
            self.states("primary", button(ButtonKind::Primary)),
            self.states("secondary", button(ButtonKind::Secondary)),
            self.states("link", button(ButtonKind::Link)),
            self.states("quiet", |id| Node::symbol(id, start, Icon::Add)),
            self.states("menu", |id| {
                Node::button(id, start, ButtonKind::Secondary)
                    .icon(Icon::Folder)
                    .opens_menu()
            }),
            self.states("unchecked", |id| Node::check_box(id, name, false)),
            self.states("checked", |id| Node::check_box(id, name, true)),
            self.states("radio", |id| {
                Node::choice(format!("{id}.group"), name, [(id, name)], None)
            }),
            self.states("chosen", |id| {
                Node::choice(format!("{id}.group"), name, [(id, name)], Some(0))
            }),
            self.states("row", |id| Node::row(id, name)),
            self.states("picked", |id| Node::row(id, name).selected(true)),
            self.states("detail", |id| {
                Node::row(id, name).detail(self.text("app.file.locked"))
            }),
            self.states("tool", |id| Node::row(id, name).icon(Icon::Rotate)),
            Node::column(
                Icon::ALL
                    .chunks(18)
                    .map(|icons| {
                        let icons = icons.iter();
                        let icon = |icon: &Icon| {
                            Node::picture(Picture::Icon(*icon, Mood::Own), 20.0, 20.0)
                        };
                        Node::line(icons.map(icon).collect()).spacing(8.0)
                    })
                    .collect(),
            )
            .spacing(8.0),
            Node::line(vec![
                field("field.empty", "").icon(Icon::Search),
                field("field.text", name),
                field("field.disabled", name).enabled(false),
            ])
            .spacing(8.0),
            Node::line(vec![
                secret("secret"),
                combo("combo"),
                combo("combo.disabled").enabled(false),
            ])
            .spacing(8.0),
            Node::progress("progress.none", start, Some(0.0)),
            Node::progress("progress.some", start, Some(0.4)),
            Node::progress("progress.all", start, Some(1.0)),
            Node::progress("progress.unknown", start, None),
            Node::line(vec![
                Node::picture(Picture::Papers { is_open: false }, 96.0, 96.0),
                self.changing(),
            ])
            .spacing(24.0),
            self.states("slider", |id| {
                let slider = Slider {
                    value: 0.4,
                    least: 0.0,
                    most: 1.0,
                };
                Node::slider(id, name, slider)
            }),
            self.states("page", |id| page(id, |_| {})),
            self.states("page.chosen", |id| page(id, |page| page.is_selected = true)),
            self.states("page.left", |id| page(id, |page| page.is_left_out = true)),
            self.states("toggled", |id| {
                Node::symbol(id, start, Icon::Rectangle).toggles(true)
            }),
            self.states("color", |id| {
                let colors = [
                    (format!("{id}.none"), start, None, false),
                    (format!("{id}.red"), name, Some(rgb(0xD62B2B)), true),
                    (format!("{id}.white"), password, Some(rgb(0xFFFFFF)), false),
                ];
                Node::colors(id, name, colors, 3)
            }),
            self.states("sample", |id| {
                Node::button(id, start, ButtonKind::Secondary).sample(rgb(0x1A3FB8))
            }),
            self.states("cut", |id| cut(id, false)),
            self.states("joined", |id| cut(id, true)),
        ])
        .spacing(10.0)
        .padding([24.0; 4])
        .width(Length::Fill)
    }

    /// Fields that the app changes while a person uses them, and what the app hears.
    fn changing(&self) -> Node {
        let name = self.text("app.password");
        // As when a password is shown.
        let secret = if self.checked {
            Node::edit("live.secret", name, self.typed.clone()).hint(self.text("app.search"))
        } else {
            Node::password("live.secret", name, Secret::new(self.typed.clone())).hint(name)
        };
        let (count, last) = &self.heard;
        Node::column(vec![
            Node::line(vec![
                Node::edit("live.capitals", name, self.capitals.clone())
                    .width(Length::Fixed(COLUMN)),
                secret.width(Length::Fixed(COLUMN)),
            ])
            .spacing(8.0),
            Node::text("live.heard", format!("{count} {last}"), TextStyle::Caption),
        ])
        .spacing(8.0)
    }

    fn live(&self) -> Node {
        let turns = ["app.pages.rotate-left", "app.pages.rotate-right"];
        let tools = [
            ToolId::Merge,
            ToolId::Split,
            ToolId::Rotate,
            ToolId::Protect,
        ];
        let tools = tools.map(|tool| texts::tool_name(self.lang, tool).to_owned());
        let pages = (0..40).map(|page| {
            let label = texts::format(self.lang, "app.pages.label", &[&(page + 1).to_string()]);
            Node::row(format!("live.page.{page}"), label).selected(self.page == Some(page))
        });
        let pages_name = self.text("app.group.pages");
        // Something that comes and goes.
        let more = self
            .checked
            .then(|| Node::text("live.more", self.text("app.needs.files"), TextStyle::Body));
        let children = [
            Node::button(
                "live.button",
                self.text("app.menu.start"),
                ButtonKind::Primary,
            ),
            Node::progress(
                "live.progress",
                self.text("app.menu.start"),
                Some(self.done),
            ),
            Node::check_box(
                "live.check",
                self.text("app.advice.password-lost"),
                self.checked,
            ),
            Node::choice(
                "live.choice",
                self.text("app.pages.move"),
                turns
                    .iter()
                    .enumerate()
                    .map(|(index, key)| (format!("live.turn.{index}"), self.text(key))),
                Some(self.side),
            ),
            Node::combo(
                "live.combo",
                self.text("app.tools"),
                tools.to_vec(),
                Some(self.tool),
            ),
            Node::edit("live.edit", self.text("app.search"), self.typed.clone()),
            Node::password("live.password", self.text("app.password"), Secret::new("")),
            Node::scroll(
                "live.pages",
                pages_name,
                Node::column(vec![
                    Node::edit("live.inside", self.text("app.password"), ""),
                    Node::list("live.list", pages_name, pages.collect()),
                ])
                .spacing(8.0)
                .width(Length::Fill),
            ),
        ];
        let children = children.into_iter().chain(more).collect();
        Node::group("live", self.text("app.desk"), children)
            .spacing(12.0)
            .padding([16.0; 4])
            .align(Align::Start, Align::Start)
            .width(Length::Fixed(300.0))
            .height(Length::Fill)
            .on(Surface::Panel)
    }
}

impl App for Gallery {
    fn title(&self) -> String {
        format!("{} --gallery", pdfapp_core::APP_NAME)
    }

    fn view(&self) -> Node {
        Node::line(vec![
            Node::scroll("states", self.text("app.tools"), self.drawn()),
            self.live(),
        ])
        .on(Surface::Desk)
        .width(Length::Fill)
        .height(Length::Fill)
    }

    fn handle(&mut self, event: Event) {
        // That happens by itself.
        if !matches!(event, Event::CameToFront | Event::Left(_)) {
            self.heard = (self.heard.0 + 1, format!("{event:?}"));
        }
        let number = |id: &str| id.rsplit('.').next().and_then(|n| n.parse().ok());
        match event {
            Event::Pressed(id) if id.as_str() == "live.button" => {
                self.done = (self.done + 0.1).min(1.0);
            }
            Event::Toggled(id) if id.as_str() == "live.check" => self.checked = !self.checked,
            Event::Selected(id) if id.as_str().starts_with("live.turn") => {
                self.side = number(id.as_str()).unwrap_or(0);
            }
            Event::Selected(id) if id.as_str().starts_with("live.page") => {
                self.page = number(id.as_str());
            }
            Event::Edited(id, text) if ["live.edit", "live.secret"].contains(&id.as_str()) => {
                self.typed = text;
            }
            Event::PasswordEdited(id, text) if id.as_str() == "live.secret" => {
                self.typed = text.reveal().to_owned();
            }
            Event::Edited(id, text) if id.as_str() == "live.capitals" => {
                self.capitals = text.to_uppercase();
            }
            Event::Picked(id, index) if id.as_str() == "live.combo" => self.tool = index,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::layout::tests::Typewriter;
    use crate::ui::{Held, Key, View, size};

    #[test]
    fn what_is_live_answers() {
        let mut gallery = Gallery::new(Lang::En);
        let mut view = View::new();
        view.show(&gallery, size(1200.0, 900.0), &mut Typewriter);
        view.set_focus(&"live.turn.0".into());
        view.key_down(Key::Down, Held::default());
        view.use_element(&"live.check".into());
        view.use_element(&"live.page.7".into());
        for event in view.take_events() {
            gallery.handle(event);
        }
        assert_eq!(gallery.side, 1);
        assert!(gallery.checked);
        assert_eq!(gallery.page, Some(7));
    }
}
