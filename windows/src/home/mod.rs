//! The window of the app: the desk with the documents, and the panel with the tools.

use pdfapp_core::{APP_NAME, Lang, texts};

use crate::ui::{
    Align, App, ButtonKind, Event, Icon, Length, Node, Picture, Size, Surface, TextStyle, size,
};

/// The size of the content of a new window, and the least it can have.
pub const WINDOW: Size = size(960.0, 640.0);
pub const LEAST_WINDOW: Size = size(720.0, 540.0);

const PANEL_WIDTH: f32 = 320.0;

pub struct Home {
    lang: Lang,
    search: String,
}

impl Home {
    pub fn new(lang: Lang) -> Home {
        Home {
            lang,
            search: String::new(),
        }
    }

    fn text(&self, key: &str) -> &'static str {
        texts::get(self.lang, key)
    }

    fn desk(&self) -> Node {
        let title = Node::text(
            "desk.title",
            self.text("app.empty.any"),
            TextStyle::Subtitle,
        );
        let detail = Node::text(
            "desk.detail",
            self.text("app.empty.detail"),
            TextStyle::Body,
        );
        let choose = Node::button(
            "desk.choose",
            self.text("app.action.choose-files"),
            ButtonKind::Secondary,
        );
        let empty = vec![
            Node::picture(Picture::Papers, 150.0, 150.0),
            Node::space(0.0, 16.0),
            title.max_width(380.0).text_align(Align::Center),
            Node::space(0.0, 4.0),
            detail
                .secondary()
                .max_width(360.0)
                .text_align(Align::Center),
            Node::space(0.0, 20.0),
            choose,
        ];
        Node::group("desk", self.text("app.desk"), empty)
            .align(Align::Center, Align::Center)
            .padding([24.0, 24.0, 24.0, 40.0])
            .width(Length::Fill)
            .height(Length::Fill)
            .on(Surface::Desk)
    }

    fn panel(&self) -> Node {
        let search = self.text("app.search");
        Node::column(vec![
            Node::edit("search", search, self.search.clone())
                .hint(search)
                .icon(Icon::Search),
            Node::list("tools", self.text("app.tools"), Vec::new()).height(Length::Fill),
        ])
        .spacing(12.0)
        .padding([16.0; 4])
        .width(Length::Fixed(PANEL_WIDTH))
        .height(Length::Fill)
        .on(Surface::Panel)
    }
}

impl App for Home {
    fn title(&self) -> String {
        APP_NAME.to_owned()
    }

    fn view(&self) -> Node {
        let line = Node::column(Vec::new())
            .on(Surface::Separator)
            .width(Length::Fixed(1.0))
            .height(Length::Fill);
        Node::line(vec![self.desk(), line, self.panel()])
            .width(Length::Fill)
            .height(Length::Fill)
    }

    fn handle(&mut self, event: Event) {
        if let Event::Edited(id, text) = event
            && id.as_str() == "search"
        {
            self.search = text;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::layout::tests::Typewriter;
    use crate::ui::{Id, View};

    fn shown(lang: Lang, window: Size) -> View {
        let mut view = View::new();
        view.show(&Home::new(lang), window, &mut Typewriter);
        view
    }

    #[test]
    fn nothing_is_cut_in_the_smallest_window() {
        for lang in Lang::ALL {
            let view = shown(*lang, LEAST_WINDOW);
            for item in view.items().iter().filter(|item| item.element().is_some()) {
                assert_eq!(item.visible(), item.rect, "{:?}", item.element());
            }
        }
    }

    #[test]
    fn the_keyboard_goes_from_the_desk_to_the_search() {
        let view = shown(Lang::En, WINDOW);
        let expected: [Id; 2] = ["desk.choose".into(), "search".into()];
        assert_eq!(view.stops(), expected);
    }

    #[test]
    fn what_is_typed_stays_in_the_field() {
        let mut home = Home::new(Lang::En);
        home.handle(Event::Edited("search".into(), "perché".into()));
        let mut view = View::new();
        view.show(&home, WINDOW, &mut Typewriter);
        let field = view.element(&"search".into()).unwrap();
        assert!(format!("{:?}", field.content()).contains("perché"));
    }
}
