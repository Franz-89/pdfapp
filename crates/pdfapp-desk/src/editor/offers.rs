//! What an app shows around the pages: the tools, the menus with their keys, the panel of the
//! properties, the zoom. The words, the order, the limits and what is enabled are decided here, so
//! that they are the same on every system: an app only gives them its look.

use pdfapp_page::{Align, Color, Content, Family, Point};

use super::commands::ZOOMS;
use super::keys::{Shortcut, shortcut_of};
use super::{Change, Command, Editor, Order, Shared, Tool};
use crate::words::percent;

/// A button of the bar with the tools, or a group of them under one button.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolGroup {
    /// The name of the group, for its button. `None` for a tool by itself.
    pub label: Option<String>,
    pub tools: Vec<ToolItem>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolItem {
    pub tool: Tool,
    pub label: String,
    /// How to use it: the tooltip, and the description for a screen reader.
    pub hint: String,
    pub is_chosen: bool,
}

/// A command with all that a menu or a button shows of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub command: Command,
    pub label: String,
    pub shortcut: Option<Shortcut>,
    pub is_enabled: bool,
    /// For what is on or off, such as bold. `None` when some of the objects selected have it and
    /// others do not, too: a menu shows it as off.
    pub is_checked: Option<bool>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    Item(Item),
    /// Between two groups of commands.
    Line,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    pub label: String,
    pub entries: Vec<Entry>,
}

/// What to show for the right button, or for the key of the menus.
#[derive(Clone, Debug, PartialEq)]
pub struct ContextMenu {
    /// Where its corner goes, in the window.
    pub at: Point,
    pub entries: Vec<Entry>,
}

/// The panel beside the pages.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    /// What the panel is, for a screen reader.
    pub name: String,
    /// What it is about: the object selected, how many they are, or the tool.
    pub title: String,
    /// Lines to show under the title, such as that a part of the object is hidden.
    pub notes: Vec<String>,
    /// From above.
    pub fields: Vec<Field>,
    /// Under the fields.
    pub buttons: Vec<Item>,
    /// In a field without one value, because the objects selected are not all the same: as a
    /// placeholder, and for a screen reader.
    pub mixed: String,
    /// The last of the colours, which opens the panel of the system.
    pub other_color: String,
}

/// One property and how to change it.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub property: Property,
    pub label: String,
    pub control: Control,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Property {
    Font,
    TextSize,
    Bold,
    Italic,
    Align,
    LineSpacing,
    Color,
    Border,
    Fill,
    Width,
    Opacity,
}

/// How a property is changed: with [`Editor::change`], and the [`Change`] written here or made with
/// [`Change::number`] and [`Change::color`].
#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    /// One of a few. None is chosen when the objects selected are not all the same.
    Choices(Vec<Choice>),
    /// `None` when some have it and others do not: pressing it then gives it to all.
    Switch {
        is_on: Option<bool>,
        press: Change,
    },
    Number(Number),
    /// One of these, or any other with the panel of the system.
    Color {
        value: Shared<Option<Color>>,
        choices: Vec<ColorChoice>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub label: String,
    pub is_chosen: bool,
    pub change: Change,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColorChoice {
    pub label: String,
    /// `None` is no colour at all.
    pub color: Option<Color>,
    pub is_chosen: bool,
    pub change: Change,
}

/// A number to type, with arrows for a step more and less, and a list of the usual ones.
#[derive(Clone, Debug, PartialEq)]
pub struct Number {
    /// `None` when the objects selected are not all the same: show the field empty.
    pub value: Option<f64>,
    /// `value` as it is written, with its unit.
    pub words: String,
    pub least: f64,
    pub most: f64,
    pub step: f64,
    pub usual: Vec<f64>,
    /// Those of `usual`, in the same order, as `words` is written.
    pub usual_words: Vec<String>,
    /// Such as "pt" and "%".
    pub unit: &'static str,
}

/// How a number can be. Outside of it what is typed becomes the nearest that can.
pub(super) struct Limits {
    pub least: f64,
    pub most: f64,
    step: f64,
    usual: &'static [f64],
    unit: &'static str,
}

impl Property {
    /// `None` for what is not a number. The opacity is in hundredths.
    pub(super) fn limits(self) -> Option<Limits> {
        let limits = |least, most, step, usual, unit| Limits {
            least,
            most,
            step,
            usual,
            unit,
        };
        Some(match self {
            Property::TextSize => limits(
                1.0,
                500.0,
                1.0,
                &[
                    8.0, 9.0, 10.0, 11.0, 12.0, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0, 32.0, 36.0,
                    48.0, 72.0, 96.0,
                ],
                "pt",
            ),
            Property::LineSpacing => limits(0.5, 5.0, 0.1, &[1.0, 1.15, 1.5, 2.0], ""),
            Property::Width => limits(
                0.1,
                100.0,
                0.5,
                &[0.5, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0],
                "pt",
            ),
            Property::Opacity => limits(5.0, 100.0, 5.0, &[25.0, 50.0, 75.0, 100.0], "%"),
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Property::Font => "app.editor.property.font",
            Property::TextSize => "app.editor.property.size",
            Property::Bold => "app.editor.property.bold",
            Property::Italic => "app.editor.property.italic",
            Property::Align => "app.editor.property.align",
            Property::LineSpacing => "app.editor.property.spacing",
            Property::Color => "app.editor.property.color",
            Property::Border => "app.editor.property.border",
            Property::Fill => "app.editor.property.fill",
            Property::Width => "app.editor.property.width",
            Property::Opacity => "app.editor.property.opacity",
        }
    }
}

const COLORS: [(&str, Color); 9] = [
    ("app.editor.color.black", Color::BLACK),
    ("app.editor.color.gray", Color(0x80, 0x80, 0x80)),
    ("app.editor.color.white", Color(0xff, 0xff, 0xff)),
    ("app.editor.color.red", Color(0xd6, 0x2b, 0x2b)),
    ("app.editor.color.orange", Color(0xf0, 0x8c, 0x00)),
    ("app.editor.color.yellow", Color::HIGHLIGHT),
    ("app.editor.color.green", Color(0x2b, 0x8a, 0x3e)),
    ("app.editor.color.blue", Color(0x1a, 0x3f, 0xb8)),
    ("app.editor.color.purple", Color(0x86, 0x2e, 0x9c)),
];
/// Light ones, under which words can be read.
const MARKERS: [(&str, Color); 5] = [
    ("app.editor.color.yellow", Color::HIGHLIGHT),
    ("app.editor.color.green", Color(0x8c, 0xe9, 0x9a)),
    ("app.editor.color.blue", Color(0x99, 0xe9, 0xf2)),
    ("app.editor.color.pink", Color(0xfc, 0xa8, 0xd0)),
    ("app.editor.color.orange", Color(0xff, 0xc0, 0x78)),
];

/// As in the menus of the systems: bring to the front and so on.
const ORDERS: [Order; 4] = [Order::Front, Order::Forward, Order::Backward, Order::Back];

/// The key of the text of a command, without what it is about.
pub(super) fn command_name(command: Command) -> &'static str {
    match command {
        Command::Undo => "app.menu.undo",
        Command::Redo => "app.menu.redo",
        Command::Zoom(_) => "app.editor.menu.view",
        Command::Cut => "app.menu.cut",
        Command::Copy => "app.menu.copy",
        Command::Paste => "app.menu.paste",
        Command::SelectAll => "app.menu.select-all",
        Command::Escape => "app.editor.command.finish",
        Command::Delete => "app.menu.remove",
        Command::Duplicate => "app.editor.did.duplicate",
        Command::Arrange(Order::Front) => "app.editor.command.front",
        Command::Arrange(Order::Forward) => "app.editor.command.forward",
        Command::Arrange(Order::Backward) => "app.editor.command.backward",
        Command::Arrange(Order::Back) => "app.editor.command.back",
        Command::Nudge(..) => "app.editor.did.move",
        Command::Grow(..) => "app.editor.did.resize",
        Command::Turn(degrees) if degrees < 0.0 => "app.pages.rotate-left",
        Command::Turn(_) => "app.pages.rotate-right",
        Command::Next => "app.editor.command.next",
        Command::Previous => "app.editor.command.previous",
        Command::EditText => "app.editor.command.edit-text",
        Command::Bold => "app.editor.property.bold",
        Command::Italic => "app.editor.property.italic",
        Command::Insert => "app.editor.command.insert",
        Command::BringBack => "app.editor.command.bring-back",
        Command::ReplaceImage => "app.editor.command.replace-image",
        Command::OtherKind => "app.editor.command.other-kind",
        Command::NewSignature => "app.editor.signature.new",
        Command::ForgetSignature => "app.editor.signature.forget",
        Command::ZoomIn => "app.editor.command.zoom-in",
        Command::ZoomOut => "app.editor.command.zoom-out",
        Command::ActualSize => "app.editor.command.actual-size",
        Command::FitPage => "app.editor.command.fit-page",
        Command::FitWidth => "app.editor.command.fit-width",
    }
}

impl Editor {
    // ------------------------------------------------------------------------------ the tools

    /// The bar with the tools, in order.
    pub fn tools(&self) -> Vec<ToolGroup> {
        let one = |tool: Tool| ToolItem {
            tool,
            label: self.text(tool.name(), &[]),
            hint: self.text(&format!("{}.hint", tool.name()), &[]),
            is_chosen: self.tool() == tool,
        };
        let alone = |tool| ToolGroup {
            label: None,
            tools: vec![one(tool)],
        };
        let shapes = [Tool::Rectangle, Tool::Ellipse, Tool::Line, Tool::Arrow];
        vec![
            alone(Tool::Select),
            alone(Tool::Text),
            alone(Tool::Image),
            alone(Tool::Highlight),
            ToolGroup {
                label: Some(self.text("app.editor.tool.shapes", &[])),
                tools: shapes.map(one).to_vec(),
            },
            alone(Tool::Ink),
            alone(Tool::Signature),
        ]
    }

    // ------------------------------------------------------------------------------ the menus

    /// A command as it is now, for a button or for a menu of the app.
    pub fn item(&self, command: Command) -> Item {
        Item {
            command,
            label: self.label(command),
            shortcut: shortcut_of(command, self.system)
                .map(|keys| keys.in_words(self.lang, self.system)),
            is_enabled: self.can(command),
            is_checked: match command {
                Command::Bold => Some(self.properties().bold == Shared::Same(true)),
                Command::Italic => Some(self.properties().italic == Shared::Same(true)),
                Command::FitPage => Some(self.view().fit() == Some(super::Fit::Page)),
                Command::FitWidth => Some(self.view().fit() == Some(super::Fit::Width)),
                Command::Zoom(zoom) => Some((self.view().zoom() - zoom).abs() < 1e-6),
                _ => None,
            },
        }
    }

    fn label(&self, command: Command) -> String {
        let text = |key: &str| self.text(key, &[]);
        // In the middle of a line all the languages here use small letters.
        let with = |key: &str, what: Option<String>| match what {
            Some(what) => format!("{}: {}", text(key), what.to_lowercase()),
            None => text(key),
        };
        match command {
            Command::Undo => with("app.menu.undo", self.undo_name()),
            Command::Redo => with("app.menu.redo", self.redo_name()),
            Command::Zoom(zoom) => percent(zoom),
            Command::OtherKind if self.state.piece().is_some() => {
                text("app.editor.command.to-added")
            }
            Command::OtherKind => text("app.editor.command.to-document"),
            _ => text(command_name(command)),
        }
    }

    /// Those of some commands that make sense for what is selected.
    fn offered(&self, commands: &[Command]) -> Vec<Command> {
        let commands = commands.iter().copied();
        commands.filter(|command| self.can(*command)).collect()
    }

    fn entries(&self, groups: &[&[Command]]) -> Vec<Entry> {
        let mut entries = Vec::new();
        for group in groups.iter().filter(|group| !group.is_empty()) {
            if !entries.is_empty() {
                entries.push(Entry::Line);
            }
            let items = group.iter().map(|&command| self.item(command));
            entries.extend(items.map(Entry::Item));
        }
        entries
    }

    /// The menus of the editor, for the bar of the window or of the Mac, in order. The first is the one
    /// that every app has already: these are its entries while the editor is on screen. Ask again
    /// when it is opened.
    pub fn menus(&self) -> Vec<Menu> {
        let menu = |key: &str, groups: &[&[Command]]| Menu {
            label: self.text(key, &[]),
            entries: self.entries(groups),
        };
        vec![
            menu(
                "app.menu.edit",
                &[
                    &[Command::Undo, Command::Redo],
                    &[Command::Cut, Command::Copy, Command::Paste],
                    &[Command::Duplicate, Command::Delete, Command::SelectAll],
                    &[Command::EditText, Command::Bold, Command::Italic],
                    &[Command::OtherKind],
                ],
            ),
            menu(
                "app.editor.menu.arrange",
                &[
                    &ORDERS.map(Command::Arrange),
                    &[Command::Turn(-90.0), Command::Turn(90.0)],
                ],
            ),
            menu(
                "app.editor.menu.view",
                &[
                    &[Command::ZoomIn, Command::ZoomOut, Command::ActualSize],
                    &[Command::FitPage, Command::FitWidth],
                ],
            ),
        ]
    }

    /// The right button was pressed at a point of the window, or, without a point, the key of the
    /// menus: selects what is there, if it is not selected already, and says what to show. The app
    /// does not call [`Editor::press`] for that button.
    pub fn open_menu(&mut self, at: Option<Point>) -> ContextMenu {
        self.give_up_action();
        if let Some(at) = at.filter(|at| at.is_finite()) {
            self.point_at(at);
        }
        self.confirm();
        let clipboard: &[Command] = &[Command::Cut, Command::Copy, Command::Paste];
        let entries = if self.is_writing() {
            self.entries(&[
                clipboard,
                &[Command::SelectAll],
                &[Command::Bold, Command::Italic],
            ])
        } else if self.state.piece().is_some() {
            let turns = [Command::Turn(-90.0), Command::Turn(90.0)];
            self.entries(&[
                &self.offered(&[Command::ReplaceImage]),
                clipboard,
                &self.offered(&[Command::Delete]),
                &self.offered(&turns),
            ])
        } else if self.state.selected.is_empty() {
            self.entries(&[
                &[Command::Paste, Command::SelectAll],
                &[Command::ActualSize, Command::FitPage, Command::FitWidth],
            ])
        } else {
            let text: &[Command] = if self.can(Command::EditText) {
                &[Command::EditText]
            } else {
                &[]
            };
            self.entries(&[
                text,
                clipboard,
                &[Command::Duplicate, Command::Delete],
                &ORDERS.map(Command::Arrange),
                &[Command::Turn(-90.0), Command::Turn(90.0)],
            ])
        };
        ContextMenu {
            at: at.unwrap_or_else(|| self.menu_place()),
            entries,
        }
    }

    // ------------------------------------------------------------------------------- the zoom

    /// The zoom as it is written, such as "150%": on the button that opens [`Editor::zoom_menu`].
    pub fn zoom_words(&self) -> String {
        percent(self.view().zoom())
    }

    pub fn zoom_menu(&self) -> Vec<Entry> {
        let usual = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0, 8.0];
        debug_assert!(usual.iter().all(|zoom| ZOOMS.contains(zoom)));
        self.entries(&[
            &[Command::FitPage, Command::FitWidth],
            &usual.map(Command::Zoom),
        ])
    }

    /// Such as "Page 3 of 10".
    pub fn page_words(&self) -> String {
        let page = u64::from(self.view().current_page().0) + 1;
        let count = self.page_count();
        self.text(
            "app.editor.page-of",
            &[&page.to_string(), &count.to_string()],
        )
    }

    /// Goes to the page whose number was typed. False when there is none.
    pub fn go_to_typed(&mut self, typed: &str) -> bool {
        let number: Option<u32> = typed.trim().parse().ok();
        let page = number.and_then(|number| number.checked_sub(1));
        let Some(page) = page.filter(|&page| (page as usize) < self.page_count()) else {
            return false;
        };
        self.go_to(pdfapp_page::PageKey(page));
        true
    }

    // ------------------------------------------------------------------------------ the panel

    /// What to show in the panel now. It is to be asked again with every change of the editor:
    /// change only the controls that are different, or the one in use would lose the focus.
    pub fn panel(&self) -> Panel {
        let found = self.properties();
        let mut fields = Vec::new();
        let mut add = |property: Property, control: Control| {
            fields.push(Field {
                property,
                label: self.text(property.name(), &[]),
                control,
            });
        };
        if !found.font.is_absent() {
            let fonts = [
                (Family::Sans, "app.editor.font.sans"),
                (Family::Serif, "app.editor.font.serif"),
                (Family::Mono, "app.editor.font.mono"),
            ];
            let choices = fonts.map(|(font, name)| Choice {
                label: self.text(name, &[]),
                is_chosen: found.font == Shared::Same(font),
                change: Change::Font(font),
            });
            add(Property::Font, Control::Choices(choices.to_vec()));
        }
        self.add_number(&mut add, Property::TextSize, found.text_size);
        for (property, value, change) in [
            (
                Property::Bold,
                found.bold,
                Change::Bold as fn(bool) -> Change,
            ),
            (Property::Italic, found.italic, Change::Italic),
        ] {
            if !value.is_absent() {
                let press = change(value != Shared::Same(true));
                let is_on = value.same();
                add(property, Control::Switch { is_on, press });
            }
        }
        if !found.align.is_absent() {
            let places = [
                (Align::Left, "app.editor.align.left"),
                (Align::Center, "app.editor.align.center"),
                (Align::Right, "app.editor.align.right"),
            ];
            let choices = places.map(|(align, name)| Choice {
                label: self.text(name, &[]),
                is_chosen: found.align == Shared::Same(align),
                change: Change::Align(align),
            });
            add(Property::Align, Control::Choices(choices.to_vec()));
        }
        self.add_number(&mut add, Property::LineSpacing, found.line_spacing);
        let color = match found.color {
            Shared::Same(color) => Shared::Same(Some(color)),
            Shared::Mixed => Shared::Mixed,
            Shared::Absent => Shared::Absent,
        };
        for (property, value) in [
            (Property::Color, color),
            (Property::Border, found.border),
            (Property::Fill, found.fill),
        ] {
            if !value.is_absent() {
                let choices = self.colors(property, value);
                add(property, Control::Color { value, choices });
            }
        }
        self.add_number(&mut add, Property::Width, found.width);
        let opacity = match found.opacity {
            Shared::Same(opacity) => Shared::Same((f64::from(opacity) * 100.0).round()),
            Shared::Mixed => Shared::Mixed,
            Shared::Absent => Shared::Absent,
        };
        self.add_number(&mut add, Property::Opacity, opacity);
        Panel {
            name: self.text("app.editor.panel", &[]),
            mixed: self.text("app.editor.mixed", &[]),
            other_color: self.text("app.editor.color.other", &[]),
            title: self.panel_title(),
            notes: self.panel_notes(),
            fields,
            buttons: self.panel_buttons(),
        }
    }

    fn add_number(
        &self,
        add: &mut impl FnMut(Property, Control),
        property: Property,
        value: Shared<f64>,
    ) {
        let (Some(limits), false) = (property.limits(), value.is_absent()) else {
            return;
        };
        let value = value.same();
        let words = value.map(|value| self.number_words(value, limits.unit));
        add(
            property,
            Control::Number(Number {
                value,
                words: words.unwrap_or_default(),
                least: limits.least,
                most: limits.most,
                step: limits.step,
                usual: limits.usual.to_vec(),
                usual_words: limits
                    .usual
                    .iter()
                    .map(|&usual| self.number_words(usual, limits.unit))
                    .collect(),
                unit: limits.unit,
            }),
        );
    }

    /// With at most two digits after the point, or the comma.
    fn number_words(&self, value: f64, unit: &str) -> String {
        let mut words = format!("{value:.2}");
        words.truncate(words.trim_end_matches('0').trim_end_matches('.').len());
        if self.lang == pdfapp_core::Lang::It {
            words = words.replace('.', ",");
        }
        match unit {
            "" => words,
            "%" => words + unit,
            unit => format!("{words} {unit}"),
        }
    }

    /// Reads what was typed in the field of a number, with a point or a comma, with its unit or
    /// without. `None` when it is not one: put back what was there.
    pub fn typed_number(&self, property: Property, typed: &str) -> Option<Change> {
        let limits = property.limits()?;
        let typed = typed.trim().trim_end_matches(limits.unit).trim();
        let value: f64 = typed.replace(',', ".").parse().ok()?;
        value.is_finite().then(|| Change::number(property, value))?
    }

    fn colors(&self, property: Property, value: Shared<Option<Color>>) -> Vec<ColorChoice> {
        let is_marker = self.tool() == Tool::Highlight && self.state.selected.is_empty()
            || !self.state.selected.is_empty()
                && self
                    .state
                    .chosen()
                    .iter()
                    .all(|object| matches!(object.content, Content::Highlight(_)));
        let colors: &[(&str, Color)] = if is_marker && property == Property::Color {
            &MARKERS
        } else {
            &COLORS
        };
        let nothing = (property != Property::Color).then_some(("app.editor.color.none", None));
        let some = colors.iter().map(|&(name, color)| (name, Some(color)));
        let all = nothing.into_iter().chain(some);
        all.map(|(name, color)| ColorChoice {
            label: self.text(name, &[]),
            color,
            is_chosen: value == Shared::Same(color),
            change: Change::of_color(property, color),
        })
        .collect()
    }

    fn panel_title(&self) -> String {
        if self.state.piece().is_some() {
            return self.name_of_selected();
        }
        if self.is_writing() {
            return self.text(Tool::Text.name(), &[]);
        }
        match self.state.only() {
            Some(only) => self.kind(only),
            None if !self.state.selected.is_empty() => self.name_of_selected(),
            None => self.text(self.tool().name(), &[]),
        }
    }

    fn panel_notes(&self) -> Vec<String> {
        let mut notes: Vec<String> = Vec::new();
        notes.extend(self.warning().map(str::to_owned));
        notes.extend(self.lost_text());
        let covered = self.covered();
        if self.state.selected.iter().any(|id| covered.contains(id)) {
            notes.push(self.text("app.editor.covered", &[]));
        }
        if self.is_about_signature() {
            notes.push(self.text("app.editor.signature.note", &[]));
        }
        notes.extend(self.notes_of_piece());
        if self.has_similar_letters() {
            notes.push(self.text("app.editor.similar-letters", &[]));
        }
        if !self.state.has_selection() && !self.is_writing() {
            notes.push(self.text(&format!("{}.hint", self.tool().name()), &[]));
        }
        notes
    }

    fn is_about_signature(&self) -> bool {
        let chosen = self.state.only();
        self.tool() == Tool::Signature
            || chosen.is_some_and(|only| matches!(only.content, Content::Signature(_)))
    }

    fn panel_buttons(&self) -> Vec<Item> {
        let mut commands = Vec::new();
        if self.can(Command::EditText) {
            commands.push(Command::EditText);
        }
        if self.is_writing() {
            commands.push(Command::Escape);
        } else if !self.state.selected.is_empty() {
            commands.extend([Command::Duplicate, Command::Delete]);
        } else if self.state.piece().is_some() {
            commands.extend(self.offered(&[Command::ReplaceImage, Command::Delete]));
        } else if self.can(Command::Insert) {
            commands.push(Command::Insert);
        }
        if self.can(Command::BringBack) {
            commands.push(Command::BringBack);
        }
        if self.is_about_signature() {
            commands.push(Command::NewSignature);
            if self.has_signature() {
                commands.push(Command::ForgetSignature);
            }
        }
        commands
            .into_iter()
            .map(|command| self.item(command))
            .collect()
    }
}
