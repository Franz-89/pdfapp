//! One property in the panel: how it is shown and changed.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::accessible::Property as Said;
use gtk::{gdk, gio, glib};
use pdfapp_desk::editor::{
    Change, Choice, ColorChoice, Control, Field, Number, Panel, Property, Shared,
};
use pdfapp_page::Color;

use super::EditorView;
use crate::panel::words;

/// How wide a colour is.
const SWATCH: i32 = 22;

pub struct Value {
    root: gtk::Widget,
    kind: Kind,
}

enum Kind {
    /// A list that opens, for what is told by its name.
    List(Rc<List>),
    /// Buttons with an icon, one of them pressed.
    Icons(Vec<gtk::ToggleButton>),
    Switch(gtk::ToggleButton),
    Number(Rc<Typed>),
    Color(Rc<Colors>),
}

/// Where a value goes in the panel.
pub enum Row {
    InList(gtk::Widget),
    InLine(gtk::Widget),
    Alone(gtk::Widget),
}

fn icon_of(property: Property, place: usize) -> &'static str {
    match (property, place) {
        (Property::Bold, _) => "format-text-bold-symbolic",
        (Property::Italic, _) => "format-text-italic-symbolic",
        (_, 0) => "format-justify-left-symbolic",
        (_, 1) => "format-justify-center-symbolic",
        _ => "format-justify-right-symbolic",
    }
}

fn icon_button(icon: &str, label: &str) -> gtk::ToggleButton {
    let button = gtk::ToggleButton::builder()
        .icon_name(icon)
        .tooltip_text(label)
        .build();
    button.update_property(&[Said::Label(label)]);
    button
}

impl Value {
    pub fn new(view: &Rc<EditorView>, field: &Field, panel: &Panel) -> Value {
        match &field.control {
            Control::Choices(choices) if field.property == Property::Align => {
                icons(view, field, choices)
            }
            Control::Choices(choices) => List::value(view, field, choices),
            Control::Switch { .. } => switch(view, field),
            Control::Number(number) => Typed::value(view, field, number),
            Control::Color { choices, .. } => Colors::value(view, field, choices, panel),
        }
    }

    pub fn row(&self) -> Row {
        let root = self.root.clone();
        match self.kind {
            Kind::List(_) | Kind::Number(_) => Row::InList(root),
            Kind::Icons(_) | Kind::Switch(_) => Row::InLine(root),
            Kind::Color(_) => Row::Alone(root),
        }
    }

    pub fn refresh(&self, field: &Field, panel: &Panel) {
        match (&self.kind, &field.control) {
            (Kind::List(list), Control::Choices(choices)) => list.refresh(choices, panel),
            (Kind::Icons(buttons), Control::Choices(choices)) => {
                for (button, choice) in buttons.iter().zip(choices) {
                    button.set_active(choice.is_chosen);
                }
            }
            (Kind::Switch(button), Control::Switch { is_on, .. }) => {
                button.set_active(*is_on == Some(true));
                // Some have it and others do not.
                let words = match is_on {
                    Some(_) => "",
                    None => &panel.mixed,
                };
                button.update_property(&[Said::Description(words)]);
            }
            (Kind::Number(typed), Control::Number(number)) => typed.refresh(number, panel),
            (Kind::Color(colors), Control::Color { value, choices }) => {
                colors.refresh(*value, choices, panel);
            }
            _ => {}
        }
    }
}

/// A button that is pressed changes something, and the keyboard goes back to the pages.
fn change(view: &EditorView, change: Change) {
    view.confirm_typed();
    view.edit(|editor| editor.change(change));
    view.take_the_keyboard();
}

fn icons(view: &Rc<EditorView>, field: &Field, choices: &[Choice]) -> Value {
    let line = gtk::Box::builder()
        .css_classes(["linked"])
        .hexpand(true)
        .halign(gtk::Align::End)
        .accessible_role(gtk::AccessibleRole::Group)
        .build();
    line.update_property(&[Said::Label(&field.label)]);
    let button = |(place, choice): (usize, &Choice)| {
        let button = icon_button(icon_of(field.property, place), &choice.label);
        let (this, to) = (Rc::downgrade(view), choice.change);
        button.connect_clicked(move |_| {
            if let Some(view) = this.upgrade() {
                change(&view, to);
            }
        });
        line.append(&button);
        button
    };
    let buttons = choices.iter().enumerate().map(button).collect();
    Value {
        root: line.upcast(),
        kind: Kind::Icons(buttons),
    }
}

fn switch(view: &Rc<EditorView>, field: &Field) -> Value {
    let button = icon_button(icon_of(field.property, 0), &field.label);
    let (this, property) = (Rc::downgrade(view), field.property);
    button.connect_clicked(move |_| {
        let Some(view) = this.upgrade() else { return };
        // What pressing it does depends on how it is now.
        let to = view.session.read(|desk| {
            let fields = desk.editor()?.panel().fields;
            let field = fields
                .into_iter()
                .find(|field| field.property == property)?;
            match field.control {
                Control::Switch { press, .. } => Some(press),
                _ => None,
            }
        });
        if let Some(to) = to {
            change(&view, to);
        }
    });
    Value {
        root: button.clone().upcast(),
        kind: Kind::Switch(button),
    }
}

// ----------------------------------------------------------------------------------- one of some

struct List {
    row: adw::ComboRow,
    is_following: Cell<bool>,
}

impl List {
    fn value(view: &Rc<EditorView>, field: &Field, choices: &[Choice]) -> Value {
        let names: Vec<&str> = choices.iter().map(|choice| choice.label.as_str()).collect();
        let row = adw::ComboRow::builder()
            .title(&field.label)
            .model(&gtk::StringList::new(&names))
            .build();
        let list = Rc::new(List {
            row: row.clone(),
            is_following: Cell::default(),
        });
        let changes: Vec<Change> = choices.iter().map(|choice| choice.change).collect();
        let (this, over) = (Rc::downgrade(&list), Rc::downgrade(view));
        row.connect_selected_notify(move |row| {
            let (Some(list), Some(view)) = (this.upgrade(), over.upgrade()) else {
                return;
            };
            if let (false, Some(&to)) = (
                list.is_following.get(),
                changes.get(row.selected() as usize),
            ) {
                change(&view, to);
            }
        });
        Value {
            root: row.upcast(),
            kind: Kind::List(list),
        }
    }

    fn refresh(&self, choices: &[Choice], panel: &Panel) {
        let chosen = choices.iter().position(|choice| choice.is_chosen);
        let place = chosen.map_or(gtk::INVALID_LIST_POSITION, |place| place as u32);
        self.is_following.set(true);
        self.row.set_selected(place);
        self.is_following.set(false);
        self.row.set_subtitle(match chosen {
            Some(_) => "",
            None => &panel.mixed,
        });
    }
}

// ------------------------------------------------------------------------------------- a number

/// A number to type, with its unit, two buttons for a step and a list of the usual ones.
struct Typed {
    field: gtk::SpinButton,
    /// What was shown last, and how it is written.
    shown: RefCell<Option<(Option<f64>, String)>>,
    is_following: Cell<bool>,
}

impl Typed {
    fn value(view: &Rc<EditorView>, about: &Field, number: &Number) -> Value {
        let property = about.property;
        let start = number.value.unwrap_or(number.usual[0]);
        let range = gtk::Adjustment::new(
            start,
            number.least,
            number.most,
            number.step,
            number.step * 10.0,
            0.0,
        );
        let field = gtk::SpinButton::builder()
            .adjustment(&range)
            .digits(2)
            .width_chars(6)
            .max_width_chars(6)
            .css_classes(["narrow"])
            .valign(gtk::Align::Center)
            .build();
        field.update_property(&[Said::Label(&about.label)]);
        let typed = Rc::new(Typed {
            field: field.clone(),
            shown: RefCell::default(),
            is_following: Cell::default(),
        });

        let over = Rc::downgrade(view);
        field.connect_input(move |field| {
            let view = over.upgrade()?;
            let written = field.text();
            let change = view
                .session
                .read(|desk| desk.editor()?.typed_number(property, &written));
            // An error would be taken as zero, and become the least: what cannot be read changes nothing.
            Some(Ok(change.and_then(value_of).unwrap_or(field.value())))
        });
        let this = Rc::downgrade(&typed);
        field.connect_output(move |field| {
            let Some(typed) = this.upgrade() else {
                return glib::Propagation::Proceed;
            };
            // As the editor writes it. After a step the editor has not answered yet, and GTK reads the field again:
            // with the words of before it would go back.
            let words = match &*typed.shown.borrow() {
                Some((value, words)) if value.is_none_or(|value| value == field.value()) => {
                    words.clone()
                }
                _ => field.value().to_string(),
            };
            if field.text() != words {
                field.set_text(&words);
            }
            glib::Propagation::Stop
        });
        let (this, over) = (Rc::downgrade(&typed), Rc::downgrade(view));
        field.connect_value_changed(move |field| {
            let (Some(typed), Some(view)) = (this.upgrade(), over.upgrade()) else {
                return;
            };
            let change = Change::number(property, field.value());
            if let (false, Some(change)) = (typed.is_following.get(), change) {
                view.edit(|editor| editor.change(change));
            }
        });
        let over = Rc::downgrade(view);
        // Before the field, which keeps the keyboard.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let inside = field.downgrade();
        keys.connect_key_pressed(move |_, key, _, _| {
            let is_enter = matches!(key, gdk::Key::Return | gdk::Key::KP_Enter);
            let both = over.upgrade().zip(inside.upgrade());
            let Some((view, field)) = both.filter(|_| is_enter) else {
                return glib::Propagation::Proceed;
            };
            field.update();
            view.leave_the_panel();
            glib::Propagation::Stop
        });
        field.add_controller(keys);
        // Not a gesture: the buttons claim the press, and it would never hear of the release.
        let click = gtk::EventControllerLegacy::new();
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        let over = Rc::downgrade(view);
        click.connect_event(move |click, event| {
            let is_release = matches!(
                event.event_type(),
                gdk::EventType::ButtonRelease | gdk::EventType::TouchEnd
            );
            if is_release && is_on_a_button(click, event) {
                let over = over.clone();
                glib::idle_add_local_once(move || {
                    if let Some(view) = over.upgrade() {
                        view.take_the_keyboard();
                    }
                });
            }
            glib::Propagation::Proceed
        });
        field.add_controller(click);

        let row = adw::ActionRow::builder()
            .title(&about.label)
            .title_lines(0)
            .activatable_widget(&field)
            .build();
        row.add_suffix(&field);
        row.add_suffix(&usual(view, about, number));
        Value {
            root: row.upcast(),
            kind: Kind::Number(typed),
        }
    }

    fn refresh(&self, number: &Number, panel: &Panel) {
        let now = Some((number.value, number.words.clone()));
        // It would take away what is being typed.
        if *self.shown.borrow() == now {
            return;
        }
        self.shown.replace(now);
        self.is_following.set(true);
        if let Some(value) = number.value {
            self.field.set_value(value);
        }
        self.field.set_text(&number.words);
        self.is_following.set(false);
        let is_mixed = number.value.is_none();
        if let Some(inside) = self.field.delegate().and_downcast::<gtk::Text>() {
            inside.set_placeholder_text(is_mixed.then_some("—"));
        }
        let words = if is_mixed { panel.mixed.as_str() } else { "" };
        self.field.set_tooltip_text(is_mixed.then_some(words));
        self.field.update_property(&[Said::Description(words)]);
    }
}

/// On one of the two buttons of the field, and not where it is typed.
fn is_on_a_button(controller: &gtk::EventControllerLegacy, event: &gdk::Event) -> bool {
    let found = || {
        let field = controller.widget()?;
        let native = field.native()?;
        let ((x, y), (left, top)) = (event.position()?, native.surface_transform());
        let at = gtk::graphene::Point::new((x - left) as f32, (y - top) as f32);
        let at = native.compute_point(&field, &at)?;
        let under = field.pick(at.x().into(), at.y().into(), gtk::PickFlags::DEFAULT)?;
        let button = gtk::Button::static_type();
        Some(under.type_().is_a(button) || under.ancestor(button).is_some())
    };
    found().unwrap_or(false)
}

fn value_of(change: Change) -> Option<f64> {
    match change {
        Change::TextSize(value) | Change::LineSpacing(value) | Change::Width(value) => Some(value),
        Change::Opacity(value) => Some((f64::from(value) * 100.0).round()),
        _ => None,
    }
}

/// The button that opens the list of the usual numbers.
fn usual(view: &Rc<EditorView>, about: &Field, number: &Number) -> gtk::MenuButton {
    let menu = gio::Menu::new();
    for (value, words) in number.usual.iter().zip(&number.usual_words) {
        let item = gio::MenuItem::new(Some(words), None);
        item.set_action_and_target_value(Some("value.set"), Some(&value.to_variant()));
        menu.append_item(&item);
    }
    let action = gio::SimpleAction::new("set", Some(glib::VariantTy::DOUBLE));
    let (over, property) = (Rc::downgrade(view), about.property);
    action.connect_activate(move |_, value| {
        let value = value.and_then(glib::Variant::get::<f64>);
        let to = value.and_then(|value| Change::number(property, value));
        if let (Some(view), Some(to)) = (over.upgrade(), to) {
            // The menu still has the keyboard, and gives it back to its button.
            glib::idle_add_local_once(move || change(&view, to));
        }
    });
    let actions = gio::SimpleActionGroup::new();
    actions.add_action(&action);
    let button = gtk::MenuButton::builder()
        .icon_name("pan-down-symbolic")
        .menu_model(&menu)
        .tooltip_text(&about.label)
        .valign(gtk::Align::Center)
        .css_classes(["flat", "usual"])
        .build();
    button.update_property(&[Said::Label(&about.label)]);
    button.insert_action_group("value", Some(&actions));
    button
}

// ------------------------------------------------------------------------------------- a colour

struct Colors {
    buttons: Vec<gtk::ToggleButton>,
    other: gtk::ToggleButton,
    /// Shown in the button for the others, when it is none of the usual ones.
    another: Rc<Cell<Option<Color>>>,
    note: gtk::Label,
}

impl Colors {
    fn value(
        view: &Rc<EditorView>,
        field: &Field,
        choices: &[ColorChoice],
        panel: &Panel,
    ) -> Value {
        let line = adw::WrapBox::builder()
            .child_spacing(4)
            .line_spacing(4)
            .accessible_role(gtk::AccessibleRole::Group)
            .build();
        line.upcast_ref::<gtk::Widget>()
            .update_property(&[Said::Label(&field.label)]);
        let button = |choice: &ColorChoice| {
            let button = swatch_button(&choice.label, swatch(Rc::new(Cell::new(choice.color))));
            let (this, to) = (Rc::downgrade(view), choice.change);
            button.connect_clicked(move |_| {
                if let Some(view) = this.upgrade() {
                    change(&view, to);
                }
            });
            line.append(&button);
            button
        };
        let buttons = choices.iter().map(button).collect();

        let another = Rc::new(Cell::new(None));
        let shown = gtk::Stack::new();
        shown.add_named(
            &gtk::Image::from_icon_name("color-select-symbolic"),
            Some("none"),
        );
        shown.add_named(&swatch(another.clone()), Some("one"));
        let other = swatch_button(&panel.other_color, shown.upcast());
        let (this, property) = (Rc::downgrade(view), field.property);
        let title = field.label.clone();
        let now = another.clone();
        other.connect_clicked(move |button| {
            if let Some(view) = this.upgrade() {
                // It is pressed only when the color is one of its own.
                button.set_active(now.get().is_some());
                ask(&view, button, &title, property);
            }
        });
        line.append(&other);

        let head = gtk::Box::builder().spacing(8).build();
        head.append(&words(&field.label, &["heading"]));
        let note = words("", &["dim-label"]);
        note.set_hexpand(true);
        note.set_xalign(1.0);
        head.append(&note);
        let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
        root.append(&head);
        root.append(&line);
        Value {
            root: root.upcast(),
            kind: Kind::Color(Rc::new(Colors {
                buttons,
                other,
                another,
                note,
            })),
        }
    }

    fn refresh(&self, value: Shared<Option<Color>>, choices: &[ColorChoice], panel: &Panel) {
        for (button, choice) in self.buttons.iter().zip(choices) {
            button.set_active(choice.is_chosen);
        }
        let is_usual = choices.iter().any(|choice| choice.is_chosen);
        let another = value.same().flatten().filter(|_| !is_usual);
        self.another.set(another);
        self.other.set_active(another.is_some());
        if let Some(shown) = self.other.child().and_downcast::<gtk::Stack>() {
            shown.set_visible_child_name(if another.is_some() { "one" } else { "none" });
            shown.visible_child().inspect(gtk::Widget::queue_draw);
        }
        self.note.set_label(match value {
            Shared::Mixed => &panel.mixed,
            _ => "",
        });
    }
}

fn swatch_button(label: &str, inside: gtk::Widget) -> gtk::ToggleButton {
    let button = gtk::ToggleButton::builder()
        .child(&inside)
        .tooltip_text(label)
        .css_classes(["flat", "circular", "swatch"])
        .build();
    button.update_property(&[Said::Label(label)]);
    button
}

/// A disc of a color. No color at all is a white one with a red line across.
fn swatch(color: Rc<Cell<Option<Color>>>) -> gtk::Widget {
    let disc = gtk::DrawingArea::builder()
        .content_width(SWATCH)
        .content_height(SWATCH)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    disc.set_draw_func(move |disc, pen, width, height| {
        let part = |of: u8| f64::from(of) / 255.0;
        let Color(red, green, blue) = color.get().unwrap_or(Color(255, 255, 255));
        let (x, y) = (f64::from(width) / 2.0, f64::from(height) / 2.0);
        let radius = x.min(y) - 0.5;
        pen.arc(x, y, radius, 0.0, std::f64::consts::TAU);
        pen.set_source_rgb(part(red), part(green), part(blue));
        let _ = pen.fill_preserve();
        // White on white, and black on black, still have an edge.
        let edge = disc.color();
        let (red, green, blue) = (edge.red(), edge.green(), edge.blue());
        pen.set_source_rgba(red.into(), green.into(), blue.into(), 0.35);
        pen.set_line_width(1.0);
        let _ = pen.stroke();
        if color.get().is_none() {
            let reach = radius * std::f64::consts::FRAC_1_SQRT_2;
            pen.move_to(x - reach, y + reach);
            pen.line_to(x + reach, y - reach);
            pen.set_source_rgb(0.84, 0.17, 0.17);
            pen.set_line_width(2.0);
            let _ = pen.stroke();
        }
    });
    disc.upcast()
}

/// Any other color, with the window of the system.
fn ask(view: &Rc<EditorView>, button: &gtk::ToggleButton, title: &str, property: Property) {
    let now = view.session.read(|desk| {
        let fields = desk.editor()?.panel().fields;
        let field = fields
            .into_iter()
            .find(|field| field.property == property)?;
        match field.control {
            Control::Color { value, .. } => value.same().flatten(),
            _ => None,
        }
    });
    let part = |of: u8| f32::from(of) / 255.0;
    let now =
        now.map(|Color(red, green, blue)| gdk::RGBA::new(part(red), part(green), part(blue), 1.0));
    let dialog = gtk::ColorDialog::builder()
        .title(title)
        .modal(true)
        .with_alpha(false)
        .build();
    let window = button.root().and_downcast::<gtk::Window>();
    let this = Rc::downgrade(view);
    glib::spawn_future_local(async move {
        // An error is the person changing their mind.
        let chosen = dialog
            .choose_rgba_future(window.as_ref(), now.as_ref())
            .await;
        let (Ok(color), Some(view)) = (chosen, this.upgrade()) else {
            return;
        };
        let part = |of: f32| (of * 255.0).round().clamp(0.0, 255.0) as u8;
        let color = Color(part(color.red()), part(color.green()), part(color.blue()));
        if let Some(to) = Change::color(property, Some(color)) {
            change(&view, to);
        }
    });
}
