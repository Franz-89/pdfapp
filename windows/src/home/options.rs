//! The options of the tool chosen, drawn from the catalogue, and the button that starts.
//!
//! Nothing here knows the single tools or their options.

use pdfapp_core::{OptionKind, OptionValue, Secret};
use pdfapp_desk::{AdviceKind, OptionView};

use super::Home;
use super::commands::Command;
use super::panel::{footer, page};
use crate::ui::{Align, ButtonKind, Icon, Length, Mood, Node, Task, TextStyle};

/// Of a control in the panel: `option.` and the key, and for a choice also the value.
fn id(key: &str) -> String {
    format!("option.{key}")
}

impl Home {
    pub(super) fn options_view(&self) -> Vec<Node> {
        let tool = self.desk.tool().expect("a tool is chosen");
        let mut content = vec![
            self.header_of_page(self.text("app.tools"), tool.name),
            Node::text("tool.description", tool.description, TextStyle::Body)
                .secondary()
                .width(Length::Fill),
            Node::space(0.0, 20.0),
        ];
        let can_run = self.desk.can_run();
        // The keyboard was on the button when the job started: it goes back there.
        let is_back = self.is_back_from_job && can_run;
        // The pages are on the desk, and get the keyboard: here is what can be done with them.
        let arranges = self.arranges();
        if arranges {
            content.extend([self.page_actions(), Node::space(0.0, 18.0)]);
        }
        let mut has_entrance = is_back || arranges;
        for option in self.desk.options() {
            let row = self.option_view(option, !has_entrance);
            has_entrance = true;
            content.extend([row, Node::space(0.0, 18.0)]);
        }
        let notes = self.desk.notes();
        for (index, note) in notes.iter().enumerate() {
            let look = match note.kind {
                AdviceKind::Locked => (Icon::Lock, Mood::Quiet),
                _ => (Icon::Warning, Mood::Warning),
            };
            let action = note.kind.action().map(|key| {
                let id = match note.kind {
                    AdviceKind::Locked => "notes.unlock",
                    _ => "notes.retry",
                };
                (id, self.text(key))
            });
            let id = format!("note.{index}");
            // That a job did not start has been said already.
            let is_new = note.kind != AdviceKind::NotStarted;
            content.push(self.note(&id, look, None, (&note.message, is_new), action));
            content.push(Node::space(0.0, 8.0));
        }
        let start = Node::button("start", tool.name, ButtonKind::Primary)
            .width(Length::Fill)
            .keys(self.keys_of(Command::Start))
            .enabled(can_run)
            // Such as while a file that has just come is being read.
            .patient();
        let start = if is_back || !has_entrance {
            start.entrance()
        } else {
            start
        };
        // With large texts in a low window it would leave no room for the options.
        let is_low = self.room.size.height < 400.0 * self.room.text_scale;
        let mut last = vec![start];
        if is_low {
            content.extend([Node::space(0.0, 10.0), self.destination_view()]);
        } else {
            last.splice(0..0, [self.destination_view(), Node::space(0.0, 4.0)]);
        }
        last.extend(self.desk.needs().map(|needs| {
            Node::text("needs", needs, TextStyle::Caption)
                .secondary()
                .told()
                .text_align(Align::Center)
                .width(Length::Fill)
        }));
        vec![page("options", tool.name, content), footer(last)]
    }

    fn option_view(&self, option: OptionView, is_first: bool) -> Node {
        let id = id(option.key);
        let label =
            Node::text(format!("{id}.label"), option.label, TextStyle::Strong).width(Length::Fill);
        // It is said with the control: alone it would be read twice.
        let label = label.silent();
        let hint = option.problem.as_deref().or(option.hint);
        let entrance = |node: Node| if is_first { node.entrance() } else { node };
        // Between which numbers: who sees the field finds out by trying.
        let range = match option.kind {
            OptionKind::Int { min, max, .. } => {
                Some(self.format("app.number.range", &[&min.to_string(), &max.to_string()]))
            }
            _ => None,
        };
        let help = hint.map(str::to_owned).or(range);
        let described = |node: Node| {
            let node = node.wrong(option.problem.is_some());
            match &help {
                Some(help) => node.help(help),
                None => node,
            }
        };
        let text = match &option.value {
            OptionValue::Text(text) => text.clone(),
            OptionValue::Int(number) => number.to_string(),
            _ => String::new(),
        };
        let mut rows = Vec::new();
        match option.kind {
            OptionKind::Choice { .. } => {
                let selected = option.choices.iter().position(|one| one.value == text);
                let choices = option.choices.iter();
                let choices = choices.map(|one| (format!("{id}.{}", one.value), one.label));
                let choice = Node::choice(id.clone(), option.label, choices, selected);
                rows.extend([label, entrance(choice)]);
            }
            OptionKind::Bool { .. } => {
                let is_on = option.value == OptionValue::Bool(true);
                rows.push(entrance(described(Node::check_box(
                    id.clone(),
                    option.label,
                    is_on,
                ))));
            }
            OptionKind::Int { min, max, .. } => {
                let number = text.trim().parse::<i64>().ok();
                let field = Node::edit(id.clone(), option.label, text)
                    .number()
                    .width(Length::Fixed(88.0 * self.room.text_scale));
                // The arrows of the keyboard do the same in the field.
                let button = |name, key, icon, is_possible: bool| {
                    Node::symbol(format!("{name}.{}", option.key), self.text(key), icon)
                        .help(option.label)
                        .aside()
                        .enabled(is_possible)
                };
                let line = Node::line(vec![
                    entrance(described(field)),
                    button(
                        "less",
                        "app.number.less",
                        Icon::Down,
                        number.is_none_or(|number| number > min),
                    ),
                    button(
                        "more",
                        "app.number.more",
                        Icon::Up,
                        number.is_none_or(|number| number < max),
                    ),
                ]);
                rows.extend([label, line.spacing(4.0)]);
            }
            OptionKind::Password => {
                let secret = match &option.value {
                    OptionValue::Password(secret) => secret.clone(),
                    _ => Secret::new(""),
                };
                let is_shown = self.in_clear.contains(option.key);
                let (name, icon) = if is_shown {
                    ("app.password.hide", Icon::EyeClosed)
                } else {
                    ("app.password.show", Icon::Eye)
                };
                let field = Node::password(id.clone(), option.label, secret).shown(is_shown);
                let eye = Node::symbol(format!("show.{}", option.key), self.text(name), icon)
                    .stays_down(is_shown);
                let line = Node::line(vec![entrance(described(field)), eye]).spacing(4.0);
                rows.extend([label, line.width(Length::Fill)]);
            }
            OptionKind::Text
            | OptionKind::PageRange { .. }
            | OptionKind::PageList
            | OptionKind::Edits => {
                let field = Node::edit(id.clone(), option.label, text)
                    .hint(option.placeholder.unwrap_or_default());
                rows.extend([label, entrance(described(field))]);
            }
        }
        if let Some(problem) = &option.problem {
            let words = Node::text(format!("{id}.problem"), problem, TextStyle::Caption);
            rows.push(self.problem(words.told()));
        } else if let Some(hint) = option.hint {
            let hint = Node::text(format!("{id}.hint"), hint, TextStyle::Caption);
            // As the label: it is the help of the control.
            let hint = if matches!(option.kind, OptionKind::Choice { .. }) {
                hint
            } else {
                hint.silent()
            };
            rows.push(hint.secondary().width(Length::Fill));
        }
        Node::column(rows).spacing(6.0).width(Length::Fill)
    }

    pub(super) fn destination_view(&self) -> Node {
        let label = self.text("app.destination");
        let chosen = self.desk.destination();
        let name = match &chosen {
            Some(folder) => folder.name.as_str(),
            None => self.text("app.destination.beside"),
        };
        let spoken = format!("{label}: {name}");
        let mut button = Node::button("destination.choose", spoken, ButtonKind::Secondary)
            .written(name)
            .icon(Icon::Folder)
            .opens_menu()
            .width(Length::Fill);
        let label = Node::text("destination.label", label, TextStyle::Strong).silent();
        let mut rows = vec![label];
        let mut problem = None;
        if let Some(folder) = chosen {
            let path = folder.folder.display().to_string();
            button = button.tip(path.clone()).help(path);
            if folder.is_missing {
                button = button.icon(Icon::Warning);
                let missing = self.format("app.destination.missing", &[&folder.name]);
                let is_told = self.desk.notes().iter().any(|note| note.message == missing);
                problem = (!is_told).then_some(missing);
            }
        }
        rows.push(button);
        rows.extend(problem.map(|problem| {
            self.problem(Node::text("destination.problem", problem, TextStyle::Caption).told())
        }));
        Node::column(rows).spacing(6.0).width(Length::Fill)
    }

    // What the person does.

    /// Whether a button was one of the options.
    pub(super) fn option_pressed(&mut self, id: &str) -> bool {
        let Some((action, key)) = id.split_once('.') else {
            return false;
        };
        match action {
            "more" | "less" => self.step(key, action == "more"),
            "show" => {
                let options = self.desk.options();
                let known = options.iter().find(|option| option.key == key);
                if let Some(key) = known.map(|option| option.key)
                    && !self.in_clear.remove(key)
                {
                    self.in_clear.insert(key);
                }
            }
            _ => return false,
        }
        true
    }

    pub(super) fn stepped(&mut self, id: &str, is_up: bool) {
        match id.strip_prefix("option.") {
            Some(key) => self.step(key, is_up),
            None if id == "search" && !is_up => self.focus_first_tool(),
            None => {
                if let Some((property, "")) = super::editor::property_of(id) {
                    self.step_property(property, is_up);
                }
            }
        }
    }

    fn step(&mut self, key: &str, is_more: bool) {
        let options = self.desk.options();
        let Some(option) = options.into_iter().find(|option| option.key == key) else {
            return;
        };
        let OptionKind::Int { min, max, default } = option.kind else {
            return;
        };
        let now = match &option.value {
            OptionValue::Int(number) => Some(*number),
            OptionValue::Text(typed) => typed.trim().parse().ok(),
            _ => None,
        };
        let next = match now {
            Some(now) => now.saturating_add(if is_more { 1 } else { -1 }),
            None => default,
        };
        let next = next.clamp(min, max);
        self.desk.set_option(option.key, next);
        // The keyboard may be on the buttons, and a field that changes by itself is silent.
        self.tasks.push(Task::Say(next.to_string()));
    }

    pub(super) fn option_toggled(&mut self, id: &str) {
        let Some(key) = id.strip_prefix("option.") else {
            return;
        };
        let options = self.desk.options();
        if let Some(option) = options.iter().find(|option| option.key == key) {
            let is_on = option.value == OptionValue::Bool(true);
            self.desk.set_option(key, !is_on);
        }
    }

    pub(super) fn option_selected(&mut self, id: &str) {
        let chosen = id.strip_prefix("option.").and_then(|id| id.split_once('.'));
        if let Some((key, value)) = chosen {
            self.desk.set_option(key, value);
        }
    }
}
