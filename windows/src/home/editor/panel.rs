//! The properties of what is selected, or of what the tool will make.
//!
//! Which there are, their limits and their words come from [`Editor::panel`]: here each kind of
//! control gets its look.

use pdfapp_desk::AdviceKind;
use pdfapp_desk::editor::{
    Change, Choice, ColorChoice, Command, Control, Editor, Field, Number, Panel, Property, Shared,
};

use super::BOARD;
use crate::home::menus::MenuAction;
use crate::home::panel::{footer, page};
use crate::home::{Home, under_any};
use crate::ui::layout::metrics::{SCROLL_BAR, SWATCH};
use crate::ui::node::SWATCH_GAP;
use crate::ui::{ButtonKind, Color, Icon, Length, MenuItem, Mood, Node, Surface, Task, TextStyle};

const MARGIN: f32 = 16.0;

/// Each property, with the end of the id of its control.
const PROPERTIES: [(Property, &str); 11] = [
    (Property::Font, "font"),
    (Property::TextSize, "size"),
    (Property::Bold, "bold"),
    (Property::Italic, "italic"),
    (Property::Align, "align"),
    (Property::LineSpacing, "spacing"),
    (Property::Color, "color"),
    (Property::Border, "border"),
    (Property::Fill, "fill"),
    (Property::Width, "width"),
    (Property::Opacity, "opacity"),
];

fn id_of(property: Property) -> String {
    let found = PROPERTIES.iter().find(|(one, _)| *one == property);
    format!("property.{}", found.expect("every property is there").1)
}

/// The property of a control, and what follows it in the id.
pub fn property_of(id: &str) -> Option<(Property, &str)> {
    let id = id.strip_prefix("property.")?;
    let (name, rest) = id.split_once('.').unwrap_or((id, ""));
    let found = PROPERTIES.iter().find(|(_, one)| *one == name);
    found.map(|(property, _)| (*property, rest))
}

fn shown(color: pdfapp_page::Color) -> Color {
    let pdfapp_page::Color(red, green, blue) = color;
    Color { red, green, blue }
}

impl Home {
    fn properties_width(&self) -> f32 {
        288.0 * (1.0 + (self.room.text_scale - 1.0) * 0.45)
    }

    pub(super) fn properties_view(&self, editor: &Editor) -> Node {
        let panel = editor.panel();
        let mut content = vec![
            Node::space(0.0, 12.0),
            Node::text("property.title", &panel.title, TextStyle::Subtitle).width(Length::Fill),
            Node::space(0.0, 8.0),
        ];
        for (index, note) in panel.notes.iter().enumerate() {
            let note = Node::text(format!("property.note.{index}"), note, TextStyle::Body);
            content.extend([note.secondary().width(Length::Fill), Node::space(0.0, 8.0)]);
        }
        content.push(Node::space(0.0, 4.0));
        let mut signs = Vec::new();
        for field in &panel.fields {
            if let Some(more) = self.signs_of(field) {
                signs.extend(more);
                continue;
            }
            // They share a line, under the size.
            if !signs.is_empty() {
                let line = Node::line(std::mem::take(&mut signs)).spacing(4.0);
                content.extend([line, Node::space(0.0, 16.0)]);
            }
            content.extend([self.property_view(&panel, field), Node::space(0.0, 16.0)]);
        }
        let is_about_signature = panel
            .buttons
            .iter()
            .any(|item| item.command == Command::NewSignature);
        if is_about_signature && let Some(signature) = self.signature_in_use(editor) {
            content.extend([signature, Node::space(0.0, 12.0)]);
        }
        let buttons = panel.buttons.iter().map(|item| {
            let name = format!("property.do.{:?}", item.command);
            let keys = item
                .shortcut
                .as_ref()
                .map(|shortcut| shortcut.words.clone());
            Node::button(name, &item.label, ButtonKind::Secondary)
                .tip(self.tip_of(&item.label, keys.as_deref()))
                .keys(keys)
                .enabled(item.is_enabled)
                .width(Length::Fill)
                .shy()
        });
        content.push(
            Node::column(buttons.collect())
                .spacing(8.0)
                .width(Length::Fill),
        );
        // That a signature will no longer be good, and the like.
        let notes = self.desk.notes();
        for (index, note) in notes.iter().enumerate() {
            let is_new = note.kind != AdviceKind::NotStarted;
            let look = (Icon::Warning, Mood::Warning);
            content.extend([
                Node::space(0.0, if index == 0 { 16.0 } else { 8.0 }),
                self.note(
                    &format!("note.{index}"),
                    look,
                    None,
                    (&note.message, is_new),
                    None,
                ),
            ]);
        }
        let last = footer(vec![self.destination_view().shy()]);
        Node::group(
            "panel",
            &panel.name,
            vec![page("editor.properties", &panel.name, content), last],
        )
        .width(Length::Fixed(self.properties_width()))
        .height(Length::Fill)
        .on(Surface::Panel)
    }

    /// The properties of a text that every program shows with the same signs.
    fn signs_of(&self, field: &Field) -> Option<Vec<Node>> {
        let id = id_of(field.property);
        let sign =
            |id: String, name: &str, icon, is_on| Node::symbol(id, name, icon).toggles(is_on).shy();
        match (field.property, &field.control) {
            (Property::Bold, Control::Switch { is_on, .. }) => {
                let is_on = *is_on == Some(true);
                Some(vec![sign(id, &field.label, Icon::Bold, is_on)])
            }
            (Property::Italic, Control::Switch { is_on, .. }) => {
                let is_on = *is_on == Some(true);
                Some(vec![sign(id, &field.label, Icon::Italic, is_on)])
            }
            (Property::Align, Control::Choices(choices)) => {
                let icons = [Icon::AlignLeft, Icon::AlignCenter, Icon::AlignRight];
                let choices = choices.iter().zip(icons).enumerate();
                let signs = choices.map(|(index, (choice, icon))| {
                    let name = format!("{}: {}", field.label, choice.label);
                    sign(format!("{id}.{index}"), &name, icon, choice.is_chosen)
                });
                Some([Node::space(4.0, 0.0)].into_iter().chain(signs).collect())
            }
            _ => None,
        }
    }

    fn property_view(&self, panel: &Panel, field: &Field) -> Node {
        let id = id_of(field.property);
        // It is said with the control: alone it would be read twice.
        let label = Node::text(format!("{id}.label"), &field.label, TextStyle::Strong)
            .silent()
            .width(Length::Fill);
        let mut rows = Vec::new();
        match &field.control {
            Control::Switch { is_on, .. } => {
                rows.push(Node::check_box(&*id, &field.label, *is_on == Some(true)));
            }
            Control::Choices(choices) => {
                let chosen = choices.iter().find(|choice| choice.is_chosen);
                let chosen = chosen.map_or(&panel.mixed, |choice| &choice.label);
                let name = format!("{}: {chosen}", field.label);
                let button = Node::button(&*id, name, ButtonKind::Secondary)
                    .written(chosen)
                    .opens_menu()
                    .width(Length::Fill)
                    .shy();
                rows.extend([label, button]);
            }
            Control::Number(number) => {
                rows.extend([label, self.number_view(&id, panel, field, number)]);
            }
            Control::Color { value, choices } => {
                rows.extend([label, self.colors_view(&id, field, choices)]);
                rows.push(self.other_color(&id, panel, *value, choices));
            }
        }
        Node::column(rows).spacing(6.0).width(Length::Fill)
    }

    fn number_view(&self, id: &str, panel: &Panel, field: &Field, number: &Number) -> Node {
        let typed = self.editing.typed.as_ref();
        let typed = typed.filter(|(field, _)| field == id);
        let words = typed.map_or(&number.words, |(_, typed)| typed);
        let mut edit = Node::edit(id, &field.label, words).number();
        if number.value.is_none() {
            edit = edit.hint(&panel.mixed).help(&panel.mixed);
        }
        // The arrows of the keyboard do the same in the field.
        let step = |name, key, icon, is_possible: bool| {
            Node::symbol(format!("{id}.{name}"), self.text(key), icon)
                .help(&field.label)
                .aside()
                .shy()
                .enabled(is_possible)
        };
        let value = number.value;
        let is_less = value.is_none_or(|value| value > number.least);
        let is_more = value.is_none_or(|value| value < number.most);
        let usual = format!("{}: {}", field.label, number.words);
        let usual = Node::symbol(
            format!("{id}.usual"),
            usual.trim_end_matches(": "),
            Icon::More,
        )
        .opens_menu()
        .shy();
        Node::line(vec![
            edit,
            step("less", "app.number.less", Icon::Down, is_less),
            step("more", "app.number.more", Icon::Up, is_more),
            usual,
        ])
        .spacing(4.0)
        .width(Length::Fill)
    }

    fn colors_view(&self, id: &str, field: &Field, choices: &[ColorChoice]) -> Node {
        let colors = choices.iter().enumerate().map(|(index, choice)| {
            (
                format!("{id}.{index}"),
                choice.label.clone(),
                choice.color.map(shown),
                choice.is_chosen,
            )
        });
        let room = self.properties_width() - 2.0 * MARGIN - SCROLL_BAR;
        // All on a line, or in two that are as long.
        const HALF: usize = 5;
        let fit = ((room + SWATCH_GAP) / (SWATCH + SWATCH_GAP)) as usize;
        let on_line = if fit >= choices.len() { fit } else { HALF };
        Node::colors(id, &field.label, colors, on_line).shy()
    }

    /// Any other colour. When it is the one in use it is seen here.
    fn other_color(
        &self,
        id: &str,
        panel: &Panel,
        value: Shared<Option<pdfapp_page::Color>>,
        choices: &[ColorChoice],
    ) -> Node {
        let is_known = choices.iter().any(|choice| choice.is_chosen);
        let other = value.same().flatten().filter(|_| !is_known);
        let button = Node::button(
            format!("{id}.other"),
            &panel.other_color,
            ButtonKind::Secondary,
        )
        .shy();
        match other {
            Some(color) => button.sample(shown(color)),
            None => button,
        }
    }

    // What the person does.

    fn field_of(&self, property: Property) -> Option<Field> {
        let panel = self.desk.editor()?.panel();
        panel
            .fields
            .into_iter()
            .find(|field| field.property == property)
    }

    fn number_of(&self, property: Property) -> Option<Number> {
        match self.field_of(property)?.control {
            Control::Number(number) => Some(number),
            _ => None,
        }
    }

    pub(in crate::home) fn change(&mut self, change: Change) {
        self.editing.typed = None;
        self.edit(|editor| editor.change(change));
    }

    /// One of the choices or of the colours, or what a check box turns.
    pub(in crate::home) fn property_chosen(&mut self, id: &str) -> bool {
        let Some((property, rest)) = property_of(id) else {
            return false;
        };
        let index = rest.parse::<usize>().ok();
        let change = match self.field_of(property).map(|field| field.control) {
            Some(Control::Switch { press, .. }) => Some(press),
            Some(Control::Choices(choices)) => index
                .and_then(|index| choices.into_iter().nth(index))
                .map(|Choice { change, .. }| change),
            Some(Control::Color { choices, .. }) => index
                .and_then(|index| choices.into_iter().nth(index))
                .map(|ColorChoice { change, .. }| change),
            _ => None,
        };
        if let Some(change) = change {
            self.change(change);
        }
        true
    }

    /// A button of the panel. False when it is of something else.
    pub(super) fn property_pressed(&mut self, id: &str) -> bool {
        if let Some(name) = id.strip_prefix("property.do.") {
            let panel = self.desk.editor().map(Editor::panel);
            let buttons = panel.map_or_else(Vec::new, |panel| panel.buttons);
            let found = buttons
                .into_iter()
                .find(|item| format!("{:?}", item.command) == name);
            if let Some(item) = found {
                self.command_on_board(item.command);
                self.tasks.push(Task::Focus(BOARD.into()));
            }
            return true;
        }
        let Some((property, what)) = property_of(id) else {
            return false;
        };
        match what {
            "" if self.choices_menu(id, property) => {}
            // Bold, italic and where the lines start.
            _ if what.is_empty() || what.parse::<usize>().is_ok() => {
                self.property_chosen(id);
            }
            "less" | "more" => self.step_property(property, what == "more"),
            "usual" => self.usual_menu(id, property),
            "other" => {
                let control = self.field_of(property).map(|field| field.control);
                let value = match control {
                    Some(Control::Color { value, .. }) => value.same().flatten(),
                    _ => None,
                };
                self.editing.colors = Some(property);
                self.tasks.push(Task::ChooseColor(value.map(shown)));
            }
            _ => {}
        }
        true
    }

    pub(in crate::home) fn color_chosen(&mut self, color: Color) {
        let Color { red, green, blue } = color;
        let color = pdfapp_page::Color(red, green, blue);
        let property = self.editing.colors.take();
        let change = property.and_then(|property| Change::color(property, Some(color)));
        if let Some(change) = change {
            self.change(change);
        }
    }

    pub(in crate::home) fn step_property(&mut self, property: Property, is_more: bool) {
        // What is being written comes before.
        self.use_typed_number(true);
        let Some(number) = self.number_of(property) else {
            return;
        };
        let step = if is_more { number.step } else { -number.step };
        // Without one value for all, from the least that is usual.
        let next = match number.value {
            Some(value) => value + step,
            None => number.usual.first().copied().unwrap_or(number.least),
        };
        self.set_number(property, next.clamp(number.least, number.most));
    }

    pub(in crate::home) fn set_number(&mut self, property: Property, value: f64) {
        if let Some(change) = Change::number(property, value) {
            self.change(change);
            // The keyboard may be on the buttons, and a field that changes by itself is silent.
            let words = self.number_of(property).map(|number| number.words);
            self.tasks.extend(words.map(Task::Say));
        }
    }

    /// Those of a property that has a few, when a button shows the one in use.
    fn choices_menu(&mut self, id: &str, property: Property) -> bool {
        let control = self.field_of(property).map(|field| field.control);
        let Some(Control::Choices(choices)) = control else {
            return false;
        };
        self.menu.clear();
        let items = choices.into_iter().map(|choice| {
            let Choice {
                label,
                is_chosen,
                change,
            } = choice;
            self.item(
                MenuAction::Change(change),
                label,
                None,
                true,
                Some(is_chosen),
            )
        });
        let items: Vec<MenuItem> = items.collect();
        self.tasks.push(Task::Menu(items, under_any(id)));
        true
    }

    fn usual_menu(&mut self, id: &str, property: Property) {
        let Some(number) = self.number_of(property) else {
            return;
        };
        self.menu.clear();
        let usual = number.usual.iter().zip(number.usual_words);
        let items: Vec<MenuItem> = usual
            .map(|(&value, words)| {
                let is_now = Some(number.value == Some(value));
                self.item(
                    MenuAction::Number(property, value),
                    words,
                    None,
                    true,
                    is_now,
                )
            })
            .collect();
        self.tasks.push(Task::Menu(items, under_any(id)));
    }

    pub(in crate::home) fn property_typed(&mut self, id: &str, text: &str) {
        self.editing.typed = Some((id.to_owned(), text.to_owned()));
    }

    /// Something selected will be different, once what is being written is used.
    pub(in crate::home) fn is_writing_another_number(&self) -> bool {
        let (Some((id, typed)), Some(editor)) = (&self.editing.typed, self.desk.editor()) else {
            return false;
        };
        let change = property_of(id).and_then(|(property, _)| {
            let now = self.number_of(property)?.value;
            let now = now.and_then(|value| Change::number(property, value));
            let next = editor.typed_number(property, typed)?;
            Some(now != Some(next))
        });
        !editor.selected().is_empty() && change == Some(true)
    }

    /// Enter in a field, or the keyboard has gone elsewhere. What is not a number leaves what was
    /// there.
    pub(in crate::home) fn use_typed_number(&mut self, has_left: bool) {
        if let Some((id, typed)) = self.editing.typed.take() {
            let property = property_of(&id).map(|(property, _)| property);
            let editor = self.desk.editor();
            let change = property.and_then(|property| editor?.typed_number(property, &typed));
            if let Some(change) = change {
                self.change(change);
            }
        }
        if !has_left {
            self.tasks.push(Task::Focus(BOARD.into()));
        }
    }
}
