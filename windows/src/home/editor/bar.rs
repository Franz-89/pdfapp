//! Above the pages: the tools, and what is told of the job that saves.

use pdfapp_core::ToolId;
use pdfapp_core::texts;
use pdfapp_desk::Stage;
use pdfapp_desk::editor::{Editor, Tool, ToolGroup, ToolItem};

use super::view::line;
use super::{Editing, TOOLS};
use crate::home::commands::{self, Command};
use crate::home::menus::MenuAction;
use crate::home::{Home, under};
use crate::ui::{Align, ButtonKind, Icon, Length, MenuItem, Mood, Node, Picture, Task, TextStyle};

/// The end of the id of a tool.
pub(super) fn word_of(tool: Tool) -> &'static str {
    match tool {
        Tool::Select => "select",
        Tool::Text => "text",
        Tool::Image => "image",
        Tool::Highlight => "highlight",
        Tool::Rectangle => "rectangle",
        Tool::Ellipse => "ellipse",
        Tool::Line => "line",
        Tool::Arrow => "arrow",
        Tool::Ink => "ink",
        Tool::Signature => "signature",
    }
}

fn icon_of(tool: Tool) -> Icon {
    match tool {
        Tool::Select => Icon::Pointer,
        Tool::Text => Icon::Text,
        Tool::Image => Icon::PdfToImages,
        Tool::Highlight => Icon::Highlight,
        Tool::Rectangle => Icon::Rectangle,
        Tool::Ellipse => Icon::Ellipse,
        Tool::Line => Icon::Line,
        Tool::Arrow => Icon::Arrow,
        Tool::Ink => Icon::Ink,
        Tool::Signature => Icon::Signature,
    }
}

/// How much is written on the bar.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    Named,
    /// Without the symbols: which tool it is, the words say better.
    Words,
    Symbols,
    /// On two lines, when not even the symbols fit in one.
    Divided,
}

/// The groups of tools that this window can use.
fn offered(editor: &Editor) -> Vec<ToolGroup> {
    let groups = editor.tools().into_iter();
    let groups = groups.map(|mut group| {
        group.tools.retain(|item| TOOLS.contains(&item.tool));
        group
    });
    groups.filter(|group| !group.tools.is_empty()).collect()
}

impl Home {
    pub(super) fn editor_bar(&self, editor: &Editor) -> Node {
        let forms = [Form::Named, Form::Words, Form::Symbols, Form::Divided];
        let forms = forms.map(|form| self.bar_in(editor, form)).to_vec();
        let name = texts::tool_name(self.lang, ToolId::Edit);
        Node::group("editor.bar", name, vec![Node::first_that_fits(forms)]).width(Length::Fill)
    }

    fn bar_in(&self, editor: &Editor, form: Form) -> Node {
        let short = || {
            let line = line(true).height(Length::Fixed(20.0 * self.room.text_scale));
            Node::line(vec![line]).padding([4.0, 0.0, 4.0, 0.0])
        };
        let button = |id: &str, name: &str, icon: Icon| {
            let named = || Node::button(id, name, ButtonKind::Quiet);
            match form {
                Form::Named => named().icon(icon),
                Form::Words if icon != Icon::Back => named(),
                _ => Node::symbol(id, name, icon),
            }
        };
        let back = self.text("app.tools");
        let back = button("back", back, Icon::Back)
            .tip(self.with_keys(self.text("app.menu.back"), Command::Back))
            .help(self.text("app.menu.back"))
            .keys(self.keys_of(Command::Back))
            .enabled(self.desk.stage() != Stage::Running);

        let mut tools = Vec::new();
        for group in offered(editor) {
            tools.push(match (&group.label, group.tools.as_slice()) {
                (None, [item]) => {
                    let ToolItem {
                        tool,
                        label,
                        hint,
                        is_chosen,
                    } = item;
                    let id = format!("editor.tool.{}", word_of(*tool));
                    button(&id, label, icon_of(*tool))
                        .tip(format!("{label}\n{hint}"))
                        .help(hint)
                        .toggles(*is_chosen)
                        .shy()
                }
                (label, tools) => {
                    let chosen = tools.iter().find(|item| item.is_chosen);
                    let label = label.as_deref().unwrap_or_default();
                    let icon = icon_of(chosen.map_or(Tool::Rectangle, |item| item.tool));
                    let name = match chosen {
                        Some(item) => format!("{label}: {}", item.label),
                        None => label.to_owned(),
                    };
                    let node = button("editor.shapes", &name, icon)
                        .written(chosen.map_or(label, |item| &item.label))
                        .opens_menu()
                        .stays_down(chosen.is_some())
                        .shy();
                    match chosen {
                        Some(item) => node.tip(format!("{name}\n{}", item.hint)).help(&item.hint),
                        None => node.tip(name),
                    }
                }
            });
        }

        let mut history = self.undo_buttons();
        history.extend(self.side_buttons());
        history.push(self.menu_button());
        let save = self.text("app.editor.unsaved.save");
        let missing = self.desk.what_is_missing().filter(|_| !self.can_save());
        let tip = missing.unwrap_or_else(|| self.with_keys(save, Command::Save));
        let save = Node::button("start", save, ButtonKind::Primary)
            .tip(tip)
            .keys(self.keys_of(Command::Save))
            .enabled(self.can_save())
            .patient()
            .shy();
        let save = if self.desk.stage() == Stage::Running {
            self.running_view_of_editor()
        } else {
            save
        };
        let gap = || Node::space(0.0, 0.0).width(Length::Fill);

        let bar = |content: Vec<Node>| {
            Node::line(content)
                .spacing(4.0)
                .align(Align::Start, Align::Center)
                .width(Length::Fill)
        };
        let content = if form == Form::Divided {
            let mut first = vec![back, gap()];
            first.extend(history);
            first.extend([Node::space(4.0, 0.0), save]);
            vec![bar(first), bar(tools)]
        } else {
            let mut all = vec![back, short()];
            all.extend(tools);
            all.push(gap());
            all.extend(history);
            all.extend([Node::space(4.0, 0.0), save]);
            vec![bar(all)]
        };
        Node::column(content)
            .spacing(4.0)
            .padding([8.0, 8.0, 12.0, 8.0])
            .width(Length::Fill)
    }

    /// What has no room beside the pages, and can be shown over them.
    fn side_buttons(&self) -> Vec<Node> {
        let sides = self.sides();
        let Editing {
            shows_panel,
            shows_sheets,
            ..
        } = self.editing;
        let button = |id: &'static str, name, icon, is_on| {
            let button = Node::symbol(id, self.text(name), icon);
            button.toggles(is_on).shy()
        };
        let sheets = (!sides.has_sheets).then(|| {
            let name = "app.editor.pages";
            button("editor.show-sheets", name, Icon::Page, shows_sheets)
        });
        let panel = (!sides.has_panel).then(|| {
            let name = "app.editor.panel";
            button("editor.show-panel", name, Icon::Properties, shows_panel)
        });
        sheets.into_iter().chain(panel).collect()
    }

    pub(super) fn shapes_menu(&mut self) {
        let groups = self.desk.editor().map_or_else(Vec::new, offered);
        let shapes = groups.into_iter().find(|group| group.label.is_some());
        self.menu.clear();
        let tools = shapes
            .map_or_else(Vec::new, |group| group.tools)
            .into_iter();
        let item = |item: ToolItem| {
            let action = MenuAction::Tool(item.tool);
            self.item(action, item.label, None, true, Some(item.is_chosen))
        };
        let items: Vec<MenuItem> = tools.map(item).collect();
        self.tasks.push(Task::Menu(items, under("editor.shapes")));
    }

    /// Above the pages, what must be known now: what came of the job, that the document is another.
    pub(super) fn strip_view(&self, editor: &Editor) -> Vec<Node> {
        let mut strips = Vec::new();
        if editor.is_outdated() {
            let accept = self.text("app.editor.outdated.accept");
            let text = editor.outdated_text();
            strips.push(self.strip(
                (Icon::Warning, Mood::Warning),
                vec![
                    Node::text("editor.outdated", text, TextStyle::Body)
                        .told()
                        .width(Length::Fill),
                ],
                vec![Node::button("editor.accept", accept, ButtonKind::Secondary).shy()],
            ));
        }
        match self.desk.stage() {
            Stage::Results => strips.extend(self.results_strip()),
            // The bar says how the job goes: the pages stay where they are.
            Stage::Tools | Stage::Options | Stage::Running => {}
        }
        strips
            .into_iter()
            .flat_map(|strip| [strip, line(false)])
            .collect()
    }

    fn strip(&self, (icon, mood): (Icon, Mood), words: Vec<Node>, buttons: Vec<Node>) -> Node {
        let side = self.icon_side();
        let sign = Node::picture(Picture::Icon(icon, mood), side, side);
        let words = |room| Node::column(words.clone()).width(room);
        let line = |content| {
            Node::line(content)
                .spacing(10.0)
                .align(Align::Start, Align::Center)
                .width(Length::Fill)
        };
        let bar = |content| Node::line(content).spacing(8.0);
        // With large words the buttons go under them.
        let beside = self.room.size.width >= 640.0 * self.room.text_scale;
        let content = if beside {
            vec![line(vec![sign, words(Length::Fill), bar(buttons)])]
        } else {
            let mut under = vec![Node::space(0.0, 0.0).width(Length::Fill)];
            under.extend(buttons);
            vec![
                line(vec![sign, words(Length::Fill)]),
                bar(under).width(Length::Fill),
            ]
        };
        Node::column(content)
            .spacing(8.0)
            .padding([16.0, 8.0, 12.0, 8.0])
            .width(Length::Fill)
    }

    /// In the place of the button that saves.
    fn running_view_of_editor(&self) -> Node {
        let name = texts::tool_name(self.lang, ToolId::Edit);
        let is_stopping = self.desk.is_stopping();
        let stop = if is_stopping {
            self.text("app.progress.stopping")
        } else {
            self.text("app.action.stop")
        };
        let progress = Node::progress("progress", name, Some(self.desk.progress() as f32));
        let progress = progress.width(Length::Fixed(80.0));
        let stop = Node::symbol("stop", stop, Icon::Close)
            .tip(self.with_keys(self.text("app.action.stop"), Command::Stop))
            .keys(self.keys_of(Command::Stop))
            .enabled(!is_stopping)
            .shy();
        Node::line(vec![progress, stop])
            .spacing(4.0)
            .align(Align::Start, Align::Center)
    }

    fn results_strip(&self) -> Option<Node> {
        let summary = self.desk.summary()?;
        let has_file = !summary.created().is_empty();
        let mut words = vec![
            Node::text("result.title", summary.title(), TextStyle::Strong)
                .heading(1)
                .width(Length::Fill),
        ];
        let (problems, _) = summary.told();
        let told: Vec<String> = if has_file {
            summary.place().into_iter().collect()
        } else {
            problems
                .iter()
                .map(|problem| problem.message.clone())
                .collect()
        };
        words.extend(told.into_iter().enumerate().map(|(index, words)| {
            Node::text(format!("result.detail.{index}"), words, TextStyle::Caption)
                .secondary()
                .width(Length::Fill)
        }));
        let mut buttons = Vec::new();
        if has_file {
            let button = |id, key| Node::button(id, self.text(key), ButtonKind::Secondary).shy();
            buttons.extend([
                button("result.show", "app.menu.reveal"),
                button("result.open", "app.menu.open"),
            ]);
        }
        let close = Node::symbol("result.close", self.text("app.menu.close"), Icon::Close);
        buttons.push(close.shy());
        let sign = if has_file {
            (Icon::Check, Mood::Own)
        } else {
            (Icon::Warning, Mood::Warning)
        };
        Some(self.strip(sign, words, buttons))
    }

    pub(super) fn tip_of(&self, name: &str, keys: Option<&str>) -> String {
        commands::tip(name, keys)
    }
}
