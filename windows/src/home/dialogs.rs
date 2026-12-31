//! What must be answered before going on: a password, whether to stop. And what is only to be
//! read, such as the keys.

use pdfapp_core::{APP_NAME, Secret};
use pdfapp_desk::editor::Signing;
use pdfapp_desk::{FileId, LeaveAnswer, LeaveQuestion};

use super::Home;
use crate::ui::{
    Align, ButtonKind, Icon, Length, Mood, Node, Picture, Surface, Task, TextStyle, Tone,
};

pub enum Dialog {
    Password(Asked),
    /// Closing would stop the job.
    Stop,
    /// What was added to a document is in no file: the desk asks.
    Leave,
    /// A signature is being drawn, and whether it is to be remembered.
    Sign(Signing, bool),
    Shortcuts,
    About,
}

/// The password of a file is being asked for.
pub struct Asked {
    pub file: FileId,
    title: String,
    typed: Secret,
    is_shown: bool,
    is_wrong: bool,
    /// What is being tried, until the answer comes.
    tried: Option<Secret>,
}

impl Dialog {
    pub fn password(file: FileId, title: String) -> Dialog {
        Dialog::Password(Asked {
            file,
            title,
            typed: Secret::new(""),
            is_shown: false,
            is_wrong: false,
            tried: None,
        })
    }
}

/// A button of a dialog. They share the line, as in Windows.
fn answer(id: &'static str, name: &str, kind: ButtonKind) -> Node {
    Node::button(id, name, kind).width(Length::Fill)
}

fn answers(buttons: Vec<Node>) -> Node {
    Node::line(buttons).spacing(8.0).width(Length::Fill)
}

/// Three share the line only while their words fit.
pub(super) fn many_answers(buttons: Vec<Node>, text_scale: f32) -> Node {
    if text_scale > 1.2 && buttons.len() > 2 {
        Node::column(buttons).spacing(8.0).width(Length::Fill)
    } else {
        answers(buttons)
    }
}

fn wrapped(id: &'static str, text: &str, style: TextStyle) -> Node {
    Node::text(id, text, style).width(Length::Fill)
}

impl Home {
    pub(super) fn dialog_view(&self) -> Option<Node> {
        let dialog = match self.dialog.as_ref()? {
            Dialog::Password(asked) => self.password_view(asked),
            Dialog::Stop => self.stop_view(),
            Dialog::Sign(signing, remembers) => self.sign_view(signing, *remembers)?,
            Dialog::Leave => self.leave_view(&self.desk.leave_question()?),
            Dialog::Shortcuts => self.shortcuts_view(),
            Dialog::About => self.about_view(),
        };
        let is_leaving = matches!(self.dialog, Some(Dialog::Leave));
        let is_signing = matches!(self.dialog, Some(Dialog::Sign(..)));
        let has_three = is_leaving || self.desk.passwords_after_this() > 0;
        let width = if has_three { 470.0 } else { 420.0 };
        let width = width * (1.0 + (self.room.text_scale - 1.0) * 0.45);
        // The sheet to sign on is always as wide.
        let width = if is_signing {
            width.max(self.least_to_sign())
        } else {
            width
        };
        let width = width.min(self.room.size.width - 48.0);
        let shade = Node::column(vec![dialog.width(Length::Fixed(width))])
            .align(Align::Center, Align::Center)
            .width(Length::Fill)
            .height(Length::Fill)
            .on(Surface::Shade);
        Some(shade)
    }

    pub(super) fn dialog_with(&self, name: &str, children: Vec<Node>) -> Node {
        Node::dialog("dialog", name, children)
            .spacing(12.0)
            .padding([24.0; 4])
    }

    fn password_view(&self, asked: &Asked) -> Node {
        let name = self.text("app.password");
        let eye = if asked.is_shown {
            Node::symbol(
                "dialog.show",
                self.text("app.password.hide"),
                Icon::EyeClosed,
            )
        } else {
            Node::symbol("dialog.show", self.text("app.password.show"), Icon::Eye)
        };
        let field = Node::password("dialog.password", name, asked.typed.clone())
            .shown(asked.is_shown)
            .wrong(asked.is_wrong)
            .entrance();
        let wrong = self.text("error.wrong-password");
        let field = if asked.is_wrong {
            field.help(wrong)
        } else {
            field
        };
        let line = Node::line(vec![field, eye.stays_down(asked.is_shown)])
            .spacing(4.0)
            .width(Length::Fill);
        let can_open = !asked.typed.reveal().is_empty() && asked.tried.is_none();
        let mut children = vec![
            wrapped("dialog.title", &asked.title, TextStyle::Subtitle),
            wrapped(
                "dialog.detail",
                self.text("app.password.detail"),
                TextStyle::Body,
            )
            .secondary(),
            line,
        ];
        if asked.is_wrong {
            // It is said at once by itself.
            let words = Node::text("dialog.problem", wrong, TextStyle::Caption);
            children.push(self.problem(words));
        }
        let open = self.text("app.password.open");
        let mut buttons = vec![answer("dialog.open", open, ButtonKind::Primary).enabled(can_open)];
        // With no other question to come it would be the same as giving up.
        if self.desk.passwords_after_this() > 0 {
            let skip = self.text("app.password.skip");
            buttons.push(answer("dialog.skip", skip, ButtonKind::Secondary));
        }
        let cancel = self.text("app.action.cancel");
        buttons.push(answer("dialog.cancel", cancel, ButtonKind::Secondary));
        children.push(Node::space(0.0, 4.0));
        children.push(many_answers(buttons, self.room.text_scale));
        self.dialog_with(&asked.title, children)
            .help(self.text("app.password.detail"))
    }

    fn stop_view(&self) -> Node {
        let title = self.text("app.close.title");
        let detail = self.text("app.close.detail");
        self.dialog_with(
            title,
            vec![
                wrapped("dialog.title", title, TextStyle::Subtitle),
                wrapped("dialog.detail", detail, TextStyle::Body).secondary(),
                Node::space(0.0, 4.0),
                answers(vec![
                    answer(
                        "dialog.stop",
                        self.text("app.close.stop"),
                        ButtonKind::Secondary,
                    ),
                    // What loses nothing is what Enter does.
                    answer(
                        "dialog.cancel",
                        self.text("app.close.continue"),
                        ButtonKind::Primary,
                    )
                    .entrance(),
                ]),
            ],
        )
        .help(detail)
    }

    fn leave_view(&self, question: &LeaveQuestion) -> Node {
        let button = |id, name: &str, kind| answer(id, name, kind);
        let mut save = button("dialog.save", &question.save, ButtonKind::Primary);
        let mut stay = button("dialog.cancel", &question.stay, ButtonKind::Secondary);
        if question.can_save {
            save = save.entrance();
        } else {
            stay = stay.entrance();
        }
        let discard = button("dialog.discard", &question.discard, ButtonKind::Secondary);
        let buttons = vec![save.enabled(question.can_save), discard, stay];
        self.dialog_with(
            &question.title,
            vec![
                wrapped("dialog.title", &question.title, TextStyle::Subtitle),
                wrapped("dialog.detail", &question.detail, TextStyle::Body).secondary(),
                Node::space(0.0, 4.0),
                many_answers(buttons, self.room.text_scale),
            ],
        )
        .help(&question.detail)
    }

    fn close_button(&self) -> Node {
        let name = self.text("app.menu.close");
        let close = answer("dialog.cancel", name, ButtonKind::Secondary).entrance();
        answers(vec![close])
    }

    fn shortcuts_view(&self) -> Node {
        let title = self.text("app.menu.shortcuts");
        let [others, of_pages] = self.shortcuts();
        let first = others.len();
        let line = |(index, (name, keys)): (usize, (String, String))| {
            Node::line(vec![
                // In one breath: what and how.
                Node::text(
                    format!("shortcut.{index}"),
                    format!("{}: {keys}", name.trim_end_matches('…')),
                    TextStyle::Body,
                )
                .written(name.trim_end_matches('…'))
                .width(Length::Fill),
                Node::text(format!("shortcut.{index}.keys"), keys, TextStyle::Body)
                    .secondary()
                    .silent(),
            ])
            .spacing(16.0)
            .width(Length::Fill)
        };
        let title_of =
            |id: String, name: &str, level| Node::text(id, name, TextStyle::Strong).heading(level);
        let gap = || Node::space(0.0, 4.0);
        let after_pages = first + of_pages.len();
        let mut lines: Vec<Node> = others.into_iter().enumerate().map(line).collect();
        lines.push(gap());
        let pages = self.text("app.group.pages");
        lines.push(title_of("shortcuts.pages".to_owned(), pages, 2));
        lines.extend((first..).zip(of_pages).map(line));

        // Those of a document come first while there is one.
        let name = pdfapp_core::texts::tool_name(self.lang, pdfapp_core::ToolId::Edit);
        let mut of_editor = vec![title_of("shortcuts.editor".to_owned(), name, 2)];
        let mut next = after_pages;
        for (index, group) in self.desk.editor_shortcuts().into_iter().enumerate() {
            of_editor.push(title_of(
                format!("shortcuts.editor.{index}"),
                &group.title,
                3,
            ));
            for row in group.rows {
                of_editor.push(line((next, (row.label, row.keys.join(", ")))));
                next += 1;
            }
            of_editor.push(gap());
        }
        let lines: Vec<Node> = if self.is_editing() {
            of_editor.into_iter().chain(lines).collect()
        } else {
            lines.push(gap());
            lines.into_iter().chain(of_editor).collect()
        };
        let list = Node::column(lines).spacing(8.0).width(Length::Fill);
        let height = (self.room.size.height - 48.0).min(560.0 * self.room.text_scale);
        self.dialog_with(
            title,
            vec![
                wrapped("dialog.title", title, TextStyle::Subtitle),
                Node::scroll("shortcuts", title, list),
                Node::space(0.0, 4.0),
                self.close_button(),
            ],
        )
        .height(Length::Fixed(height))
    }

    fn about_view(&self) -> Node {
        let title = self.format("app.menu.about", &[APP_NAME]);
        let version = self.format("app.about.version", &[env!("CARGO_PKG_VERSION")]);
        let quiet = |id, key| wrapped(id, self.text(key), TextStyle::Body).secondary();
        let words = Node::column(vec![
            wrapped("dialog.title", APP_NAME, TextStyle::Subtitle),
            wrapped("about.version", &version, TextStyle::Body).secondary(),
        ])
        .width(Length::Fill);
        let picture = Picture::Papers { is_open: false };
        let head = Node::line(vec![Node::picture(picture, 64.0, 64.0), words])
            .spacing(12.0)
            .align(Align::Start, Align::Center)
            .width(Length::Fill);
        self.dialog_with(
            &title,
            vec![
                head,
                quiet("about.license", "app.about.license"),
                quiet("about.others", "app.about.others"),
                Node::space(0.0, 4.0),
                self.close_button(),
            ],
        )
        .help(version)
    }

    pub(super) fn dialog_pressed(&mut self, id: &str) {
        match (id, &mut self.dialog) {
            ("dialog.open", _) => self.try_password(),
            ("dialog.show", Some(Dialog::Password(asked))) => asked.is_shown = !asked.is_shown,
            ("dialog.stop", _) => {
                self.dialog = None;
                self.leave();
            }
            ("dialog.cancel", Some(Dialog::Password(_))) => {
                self.dialog = None;
                self.desk.stop_passwords();
            }
            ("dialog.save", _) => self.desk.answer_leaving(LeaveAnswer::Save),
            ("dialog.discard", _) => self.desk.answer_leaving(LeaveAnswer::Discard),
            ("dialog.cancel", Some(Dialog::Leave)) => {
                self.is_leaving = false;
                self.desk.answer_leaving(LeaveAnswer::Stay);
            }
            ("dialog.skip", _) => {
                self.dialog = None;
                self.desk.skip_password();
            }
            ("dialog.cancel", _) => self.dialog = None,
            (_, Some(Dialog::Sign(..))) => self.sign_pressed(id),
            _ => {}
        }
    }

    pub(super) fn password_typed(&mut self, id: &str, secret: Secret) {
        if let Some(key) = id.strip_prefix("option.") {
            self.desk.type_option(key, secret.reveal());
        } else if let Some(Dialog::Password(asked)) = &mut self.dialog {
            asked.is_wrong &= secret.reveal().is_empty();
            asked.typed = secret;
        }
    }

    pub(super) fn try_password(&mut self) {
        let Some(Dialog::Password(asked)) = &mut self.dialog else {
            return;
        };
        if !asked.typed.reveal().is_empty() && asked.tried.is_none() {
            asked.tried = Some(asked.typed.clone());
            asked.is_wrong = false;
            let (file, typed) = (asked.file, asked.typed.clone());
            self.desk.unlock(file, typed);
        }
    }

    pub(super) fn password_tried(&mut self, file: FileId, is_right: bool) {
        let Some(Dialog::Password(asked)) = &mut self.dialog else {
            return;
        };
        if asked.file != file {
            return;
        }
        if is_right {
            self.dialog = None;
            return;
        }
        asked.is_wrong = true;
        // Unless the person is already writing another one.
        if asked.tried.take().as_ref() == Some(&asked.typed) {
            asked.typed = Secret::new("");
        }
        asked.is_shown = false;
        let wrong = self.text("error.wrong-password").to_owned();
        self.tasks.push(Task::Say(wrong));
        self.tasks.push(Task::Focus("dialog.password".into()));
    }

    /// Of a symbol beside a line of text.
    pub(super) fn icon_side(&self) -> f32 {
        (20.0 * self.room.text_scale).round()
    }

    /// What must be corrected, under its field, with a sign: the colour alone does not tell it from
    /// a hint.
    pub(super) fn problem(&self, words: Node) -> Node {
        let side = (14.0 * self.room.text_scale).round();
        let sign = Node::picture(Picture::Icon(Icon::Warning, Mood::Problem), side, side);
        // Beside the first line.
        let sign = Node::column(vec![sign]).padding([0.0, 1.0, 0.0, 0.0]);
        let words = words.tone(Tone::Problem).width(Length::Fill);
        let line = Node::line(vec![sign, words]);
        line.spacing(6.0).width(Length::Fill)
    }

    /// A symbol and some words in a quiet box, with a button when something can be done.
    pub(super) fn note(
        &self,
        id: &str,
        (icon, mood): (Icon, Mood),
        title: Option<&str>,
        (message, is_told): (&str, bool),
        button: Option<(&str, &str)>,
    ) -> Node {
        let title = title.map(|title| {
            Node::text(format!("{id}.title"), title, TextStyle::Strong)
                .heading(2)
                .width(Length::Fill)
        });
        let message =
            Node::text(format!("{id}.text"), message, TextStyle::Body).width(Length::Fill);
        let message = if is_told { message.told() } else { message };
        let button = button.map(|(id, name)| {
            let button = Node::button(id, name, ButtonKind::Secondary);
            Node::column(vec![Node::space(0.0, 8.0), button])
        });
        let words = title.into_iter().chain([message]).chain(button).collect();
        let side = self.icon_side();
        Node::line(vec![
            Node::picture(Picture::Icon(icon, mood), side, side),
            Node::column(words).width(Length::Fill),
        ])
        .spacing(10.0)
        .padding([12.0, 10.0, 12.0, 12.0])
        .width(Length::Fill)
        .on(Surface::Note)
    }
}
