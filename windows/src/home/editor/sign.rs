//! Where a signature is made: drawn on a sheet with the mouse, a finger or a pen, or taken from an
//! image.

use std::rc::Rc;
use std::sync::Arc;

use pdfapp_desk::editor::{Editor, Look, Mark, SignatureSource, Signing, SigningWords};
use pdfapp_page::{ObjectId, Point as At};

use super::{BOARD, IMAGES};
use crate::home::Home;
use crate::home::dialogs::{Dialog, many_answers};
use crate::ui::board::Images;
use crate::ui::layout::metrics::SCROLL_BAR;
use crate::ui::{
    Align, ButtonKind, Event, Icon, Length, Marks, Mood, Node, Pen, Picture, Size, Task, TextStyle,
    size,
};

/// Its own units are those of the lines.
const SHEET: Size = size(480.0, 180.0);

/// The signature that is in use, in the panel.
const SMALL: Size = size(200.0, 64.0);

fn marks(looks: Vec<Arc<Look>>, by: At, images: Images, width: f32) -> Marks {
    let id = ObjectId::default();
    let looks = looks.into_iter();
    Marks {
        marks: Rc::new(looks.map(|look| Mark::Object { id, look, by }).collect()),
        images,
        width,
    }
}

/// Inside the edge of a dialog, on both sides.
const EDGES: f32 = 48.0;
/// The ring around what has the keyboard, where what scrolls would cut it.
const RING: f32 = 4.0;

/// The image, and what takes away from the drawing: on a line, or on two when the words are long.
fn small_buttons(words: &SigningWords, is_empty: bool) -> Node {
    let quiet = |id, name: &str| Node::button(id, name, ButtonKind::Secondary);
    let gap = || Node::space(0.0, 0.0).width(Length::Fill);
    let image = || quiet("dialog.image", &words.use_image).entrance();
    let fewer = || {
        [
            quiet("dialog.undo", &words.undo).enabled(!is_empty),
            quiet("dialog.clear", &words.clear).enabled(!is_empty),
        ]
    };
    let line = |nodes: Vec<Node>| Node::line(nodes).spacing(8.0).width(Length::Fill);
    let mut one = vec![image(), gap()];
    one.extend(fewer());
    let mut below = vec![gap()];
    below.extend(fewer());
    let two = Node::column(vec![line(vec![image(), gap()]), line(below)])
        .spacing(8.0)
        .width(Length::Fill);
    Node::first_that_fits(vec![line(one), two]).width(Length::Fill)
}

impl Home {
    /// Larger words in a low window: what is in the middle scrolls.
    fn signs_in_little_room(&self) -> bool {
        let needed = if self.editing.asks_to_sign {
            632.0
        } else {
            560.0
        };
        self.room.size.height < needed * self.room.text_scale
    }

    /// The window was to be closed, and what is drawn would have been lost.
    pub(in crate::home) fn asks_to_sign(&mut self) {
        if std::mem::replace(&mut self.editing.asks_to_sign, true) {
            // It is there already, and who listens hears only what is new.
            let words = self.text("app.editor.unsaved.detail").to_owned();
            self.tasks.push(Task::Say(words));
        }
        self.tasks.push(Task::Focus("dialog.sign".into()));
    }

    /// Something was drawn on the sheet, and not yet used.
    pub(in crate::home) fn has_half_a_signature(&self) -> bool {
        matches!(&self.dialog, Some(Dialog::Sign(signing, _)) if !signing.is_empty())
    }

    /// How wide the dialog is at least: the sheet has its size.
    pub(in crate::home) fn least_to_sign(&self) -> f32 {
        let beside = if self.signs_in_little_room() {
            2.0 * RING + SCROLL_BAR
        } else {
            0.0
        };
        SHEET.width + EDGES + beside
    }

    pub(in crate::home) fn sign_view(&self, signing: &Signing, remembers: bool) -> Option<Node> {
        let words = self.desk.editor()?.signing_words();
        let is_empty = signing.is_empty();
        let drawn = (!is_empty).then(|| {
            marks(
                signing.looks(),
                At::default(),
                Images::default(),
                SHEET.width,
            )
        });
        let quiet = |id, name: &str| Node::button(id, name, ButtonKind::Secondary);
        let caption = |id, text: &str| {
            Node::text(id, text, TextStyle::Caption)
                .secondary()
                .width(Length::Fill)
        };
        let body = |text: &str| Node::text("dialog.detail", text, TextStyle::Body);
        // It can be done without drawing: from an image.
        let small = small_buttons(&words, is_empty);
        let sign = Node::button("dialog.sign", &words.sign, ButtonKind::Primary)
            .width(Length::Fill)
            .enabled(!is_empty);
        let cancel = quiet("dialog.cancel", &words.cancel).width(Length::Fill);
        let pad = Node::pad("dialog.pad", &words.draw_here, drawn, SHEET);
        let content = Node::column(vec![
            Node::column(vec![pad])
                .align(Align::Start, Align::Center)
                .width(Length::Fill),
            Node::space(0.0, 4.0),
            small,
            Node::space(0.0, 4.0),
            body(&words.note).secondary().width(Length::Fill),
            Node::check_box("dialog.remember", &words.remember, remembers).help(&words.kept),
            caption("dialog.kept", &words.kept).silent(),
        ])
        .spacing(4.0)
        .width(Length::Fill);
        let title = Node::text("dialog.title", &words.title, TextStyle::Subtitle);
        let answers = many_answers(vec![sign, cancel], self.room.text_scale);
        let is_low = self.signs_in_little_room();
        let content = if is_low {
            let content = content.padding([RING; 4]);
            Node::scroll("dialog.scroll", &words.title, content)
        } else {
            content
        };
        let mut parts = vec![title.width(Length::Fill), content];
        if self.editing.asks_to_sign && !is_empty {
            let words = self.text("app.editor.unsaved.detail");
            let side = (16.0 * self.room.text_scale).round();
            let line = Node::line(vec![
                Node::picture(Picture::Icon(Icon::Warning, Mood::Warning), side, side),
                Node::text("dialog.warning", words, TextStyle::Body)
                    .told()
                    .width(Length::Fill),
            ]);
            parts.push(line.spacing(8.0).width(Length::Fill));
        }
        parts.push(answers);
        let dialog = self.dialog_with(&words.title, parts).help(&words.note);
        Some(if is_low {
            dialog.height(Length::Fixed(self.room.size.height - 48.0))
        } else {
            dialog
        })
    }

    /// The signature that a click puts, above the buttons for another.
    pub(super) fn signature_in_use(&self, editor: &Editor) -> Option<Node> {
        let (look, bounds) = editor.signature_look()?;
        let room = bounds.size();
        let scale = f64::from(SMALL.width - 16.0) / room.width.max(1.0);
        let scale = scale.min(f64::from(SMALL.height - 16.0) / room.height.max(1.0));
        let (width, height) = (
            f64::from(SMALL.width) / scale,
            f64::from(SMALL.height) / scale,
        );
        // In the middle of the sheet.
        let by = At::new(
            (width - room.width) / 2.0 - bounds.left,
            (height - room.height) / 2.0 - bounds.top,
        );
        let images = Images::for_signature(&look, editor.signature_picture());
        let marks = marks(vec![look], by, images, width as f32);
        Some(Node::drawing(marks, SMALL))
    }

    pub(in crate::home) fn pen(&mut self, pen: Pen) {
        let Some(Dialog::Sign(signing, _)) = &mut self.dialog else {
            return;
        };
        match pen {
            Pen::Down(at) => signing.press(at.x.into(), at.y.into()),
            Pen::Moves(at) => signing.moved(at.x.into(), at.y.into()),
            Pen::Up => signing.release(),
        }
    }

    /// A button of the dialog. The others are of every dialog.
    pub(in crate::home) fn sign_pressed(&mut self, id: &str) {
        let Some(Dialog::Sign(signing, remembers)) = &mut self.dialog else {
            return;
        };
        match id {
            "dialog.remember" => *remembers = !*remembers,
            "dialog.undo" => signing.undo(),
            "dialog.clear" => signing.clear(),
            "dialog.image" => self.tasks.push(Task::ChooseFiles(IMAGES)),
            "dialog.sign" if !signing.is_empty() => {
                let (signing, remembers) = (std::mem::take(signing), *remembers);
                self.dialog = None;
                self.sign(SignatureSource::Drawn(signing), remembers);
            }
            _ => {}
        }
    }

    pub(super) fn sign(&mut self, source: SignatureSource, remembers: bool) {
        self.edit(|editor| editor.sign_with(source, remembers));
        self.tasks.push(Task::Focus(BOARD.into()));
    }

    pub(in crate::home) fn is_of_signature(event: &Event) -> bool {
        matches!(event, Event::Toggled(id) if id.as_str() == "dialog.remember")
    }
}
