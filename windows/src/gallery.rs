//! Every element in every state, in one window: to look at them, and to try them from the tests.
//! `pdfapp-desktop --gallery`, only in debug builds. The words are borrowed from the texts of
//! the app.

use pdfapp_core::{Lang, ToolId, texts};

use crate::ui::{
    Align, App, ButtonKind, Event, Icon, Length, Look, Node, Picture, Surface, TextStyle,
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
    submits: usize,
    upper: String,
    picks: usize,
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
            submits: 0,
            upper: String::new(),
            picks: 0,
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
            Node::password(id, password)
                .hint(password)
                .width(Length::Fixed(COLUMN * 1.5))
        };
        let sample = self.text("app.empty.any");
        let swap = if self.checked {
            Node::edit("trial.swap", "Swap", "shown").hint("shown hint")
        } else {
            Node::password("trial.swap", "Swap").hint("secret hint")
        };
        let gone = if self.checked {
            Node::space(300.0, 32.0)
        } else {
            Node::edit("trial.gone", "Gone", "gone").width(Length::Fixed(300.0))
        };
        Node::column(vec![
            gone,
            Node::text("trial.submits", format!("submits {} picks {} tool {}", self.submits, self.picks, self.tool), TextStyle::Body),
            Node::edit("trial.upper", "Upper", self.upper.clone()).width(Length::Fixed(300.0)),
            swap.width(Length::Fixed(300.0)),
            Node::row("trial.long", format!("Relazione {} finale.pdf", "lunghissima ".repeat(30))).detail("12 pagine"),
            Node::row("trial.rtl", "\u{5d7}\u{5d5}\u{5d6}\u{5d4} 2026 \u{627}\u{644}\u{639}\u{631}\u{628}\u{64a}\u{629}.pdf"),
            Node::row("trial.emoji", "\u{1f600} \u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467} vacanze \u{1f1ee}\u{1f1f9}.pdf"),
            Node::button("trial.button", "Scegli i documenti da unire e poi salva il risultato in una cartella diversa da quella di partenza", ButtonKind::Primary).width(Length::Fixed(300.0)),
            Node::text("sample.subtitle", sample, TextStyle::Subtitle),
            Node::text("sample.strong", sample, TextStyle::Strong),
            Node::text("sample.body", sample, TextStyle::Body),
            Node::text("sample.secondary", sample, TextStyle::Body).secondary(),
            Node::text("sample.caption", sample, TextStyle::Caption).secondary(),
            self.states("primary", button(ButtonKind::Primary)),
            self.states("secondary", button(ButtonKind::Secondary)),
            self.states("link", button(ButtonKind::Link)),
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
            Node::picture(Picture::Papers, 96.0, 96.0),
        ])
        .spacing(10.0)
        .padding([24.0; 4])
        .width(Length::Fill)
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
        let rows = std::env::var("PDFAPP_TRIAL_ROWS")
            .ok()
            .and_then(|n| n.parse().ok());
        let pages = (0..rows.unwrap_or(40)).map(|page: usize| {
            let label = texts::format(self.lang, "app.pages.label", &[&(page + 1).to_string()]);
            let row =
                Node::row(format!("live.page.{page}"), label).selected(self.page == Some(page));
            if rows.is_some() {
                row.detail(format!("{page} KB"))
            } else {
                row
            }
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
            Node::password("live.password", self.text("app.password")),
            Node::scroll(
                "live.pages",
                pages_name,
                Node::list("live.list", pages_name, pages.collect()),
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
            Event::Edited(id, text) if id.as_str() == "live.edit" => self.typed = text,
            Event::Picked(id, index) if id.as_str() == "live.combo" => {
                self.tool = index;
                self.picks += 1;
            }
            Event::Submitted(_) => self.submits += 1,
            Event::Edited(id, text) if id.as_str() == "trial.upper" => {
                self.upper = text.to_uppercase();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::layout::tests::Typewriter;
    use crate::ui::{Key, View, size};

    #[test]
    fn what_is_live_answers() {
        let mut gallery = Gallery::new(Lang::En);
        let mut view = View::new();
        view.show(&gallery, size(1200.0, 900.0), &mut Typewriter);
        view.set_focus(&"live.turn.0".into());
        view.key_down(Key::Down);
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
