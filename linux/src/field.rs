//! An option with its name, the control for its kind, its hint and what is wrong with it. It
//! knows the kinds and not the single options, which are in the catalogue.

use std::rc::Rc;

use adw::prelude::*;
use gtk::accessible::{Property, Relation, State};
use gtk::glib;
use pdfapp_core::{OptionKind, OptionValue};
use pdfapp_desk::{ChoiceView, OptionView};

use crate::panel::words;
use crate::session::Session;

/// The room for a control in the panel, with text of the normal size.
const WIDTH: f64 = 264.0;
/// Around the words of a choice.
const AROUND: f64 = 26.0;

pub struct Field {
    pub root: gtk::Box,
    pub key: &'static str,
    /// The hint, or what to correct.
    note: gtk::Label,
    control: gtk::Widget,
    /// Where something is typed, for what is not typed there but chosen elsewhere, and who hears
    /// the typing.
    entry: Option<(gtk::Entry, glib::SignalHandlerId)>,
}

impl Field {
    pub fn new(session: &Rc<Session>, option: &OptionView) -> Field {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .build();
        let has_name_inside = matches!(
            option.kind,
            OptionKind::Bool { .. } | OptionKind::Int { .. }
        );
        let name = words(option.label, &["heading"]);
        if !has_name_inside {
            root.append(&name);
        }
        let key = option.key;
        let mut entry = None;
        let control: gtk::Widget = match option.kind {
            OptionKind::Choice { .. } => choice(session, option),
            OptionKind::Int { min, max, .. } => {
                let (row, field) = number(session, option, min as f64, max as f64);
                boxed(&root, &row);
                field.upcast()
            }
            OptionKind::Bool { .. } => {
                let row = adw::SwitchRow::builder()
                    .title(option.label)
                    .title_lines(0)
                    .active(option.value == OptionValue::Bool(true))
                    .build();
                let session = session.clone();
                row.connect_active_notify(move |row| {
                    session.run(|desk| desk.set_option(key, row.is_active()));
                });
                boxed(&root, &row);
                row.upcast()
            }
            OptionKind::Password => {
                let field = gtk::PasswordEntry::builder()
                    .show_peek_icon(true)
                    .activates_default(true)
                    .build();
                if let OptionValue::Password(password) = &option.value {
                    field.set_text(password.reveal());
                }
                follow_the_typing(session, key, &field);
                field.upcast()
            }
            OptionKind::Text
            | OptionKind::PageRange { .. }
            | OptionKind::PageList
            | OptionKind::Edits => {
                let field = gtk::Entry::builder()
                    .activates_default(true)
                    .placeholder_text(option.placeholder.unwrap_or_default())
                    .text(typed(&option.value))
                    .build();
                let heard = follow_the_typing(session, key, &field);
                entry = Some((field.clone(), heard));
                field.upcast()
            }
        };
        if control.parent().is_none() {
            root.append(&control);
        }
        let note = words("", &["caption"]);
        root.append(&note);
        control.update_property(&[Property::Label(option.label)]);
        control.update_relation(&[Relation::DescribedBy(&[note.upcast_ref()])]);
        let field = Field {
            root,
            key,
            note,
            control,
            entry,
        };
        field.refresh(option);
        field
    }

    pub fn take_focus(&self) -> bool {
        // A list would keep it for itself, where the arrows and the space bar do nothing.
        if let Some(list) = self.control.downcast_ref::<gtk::ListBox>() {
            return chosen(list).is_some_and(|row| row.grab_focus());
        }
        self.control.grab_focus() || self.control.child_focus(gtk::DirectionType::TabForward)
    }

    /// Says what is wrong now, and follows a value that was not typed here.
    pub fn refresh(&self, option: &OptionView) {
        if let Some((entry, heard)) = &self.entry
            && entry.text() != typed(&option.value)
        {
            // It empties the field first: heard as typing, it would be something to undo.
            entry.block_signal(heard);
            entry.set_text(typed(&option.value));
            entry.unblock_signal(heard);
        }
        let is_wrong = option.problem.is_some();
        let words = option
            .problem
            .as_deref()
            .or(option.hint)
            .unwrap_or_default();
        if self.note.label() != words {
            self.note.set_label(words);
            if is_wrong {
                let message = option.problem.as_deref().unwrap_or_default();
                self.control
                    .announce(message, gtk::AccessibleAnnouncementPriority::Medium);
            }
        }
        self.note.set_visible(!words.is_empty());
        let (add, remove) = if is_wrong {
            ("error", "dim-label")
        } else {
            ("dim-label", "error")
        };
        self.note.add_css_class(add);
        self.note.remove_css_class(remove);
        if is_wrong {
            self.control.add_css_class("error");
        } else {
            self.control.remove_css_class("error");
        }
        let state = match is_wrong {
            true => gtk::AccessibleInvalidState::True,
            false => gtk::AccessibleInvalidState::False,
        };
        self.control.update_state(&[State::Invalid(state)]);
    }
}

fn typed(value: &OptionValue) -> &str {
    match value {
        OptionValue::Text(text) => text,
        _ => "",
    }
}

fn follow_the_typing(
    session: &Rc<Session>,
    key: &'static str,
    field: &impl IsA<gtk::Editable>,
) -> glib::SignalHandlerId {
    let session = session.clone();
    field.connect_changed(move |field| {
        let typed = field.text();
        session.run(|desk| desk.type_option(key, &typed));
    })
}

/// Rows are always in a list.
fn boxed(root: &gtk::Box, row: &impl IsA<gtk::Widget>) {
    let list = rows();
    list.append(row);
    root.append(&list);
}

pub fn rows() -> gtk::ListBox {
    gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build()
}

/// The row of libadwaita for numbers is not told to who listens, in version 1.10: this one is.
fn number(
    session: &Rc<Session>,
    option: &OptionView,
    min: f64,
    max: f64,
) -> (adw::ActionRow, gtk::SpinButton) {
    let now = match option.value {
        OptionValue::Int(number) => number as f64,
        _ => min,
    };
    let range = gtk::Adjustment::new(now, min, max, 1.0, 10.0, 0.0);
    let field = gtk::SpinButton::builder()
        .adjustment(&range)
        .valign(gtk::Align::Center)
        .activates_default(true)
        .build();
    // What is typed, also before it is a good number.
    follow_the_typing(session, option.key, &field);
    let row = adw::ActionRow::builder()
        .title(option.label)
        .title_lines(0)
        .activatable_widget(&field)
        .build();
    row.add_suffix(&field);
    (row, field)
}

/// Side by side when the words fit, otherwise one under the other.
fn choice(session: &Rc<Session>, option: &OptionView) -> gtk::Widget {
    let now = typed(&option.value).to_owned();
    if fits_in_a_line(&option.choices) {
        return in_a_line(session, option, &now).upcast();
    }
    let list = rows();
    let mut first: Option<gtk::CheckButton> = None;
    for choice in &option.choices {
        let check = gtk::CheckButton::builder()
            .active(choice.value == now)
            .valign(gtk::Align::Center)
            .build();
        check.set_group(first.as_ref());
        first.get_or_insert_with(|| check.clone());
        check.update_property(&[Property::Label(choice.label)]);
        let (session, key, value) = (session.clone(), option.key, choice.value);
        check.connect_toggled(move |check| {
            if check.is_active() {
                session.run(|desk| desk.set_option(key, value));
            }
        });
        let row = adw::ActionRow::builder()
            .title(choice.label)
            .activatable_widget(&check)
            .build();
        row.add_prefix(&check);
        list.append(&row);
    }
    list.upcast()
}

/// The row of the choice made now.
fn chosen(list: &gtk::ListBox) -> Option<adw::ActionRow> {
    let rows = (0..).map_while(|index| list.row_at_index(index));
    rows.filter_map(|row| row.downcast::<adw::ActionRow>().ok())
        .find(|row| {
            let check = row.activatable_widget().and_downcast::<gtk::CheckButton>();
            check.is_some_and(|check| check.is_active())
        })
}

fn in_a_line(session: &Rc<Session>, option: &OptionView, now: &str) -> adw::ToggleGroup {
    let group = adw::ToggleGroup::builder()
        .homogeneous(true)
        .hexpand(true)
        .build();
    for choice in &option.choices {
        let toggle = adw::Toggle::builder()
            .name(choice.value)
            .label(choice.label)
            .build();
        group.add(toggle);
    }
    group.set_active_name(Some(now));
    let (session, key) = (session.clone(), option.key);
    group.connect_active_name_notify(move |group| {
        if let Some(value) = group.active_name() {
            session.run(|desk| desk.set_option(key, value.as_str()));
        }
    });
    group
}

fn fits_in_a_line(choices: &[ChoiceView]) -> bool {
    // The panel grows with the text.
    let scale = pdfapp_linux::style::text_scale();
    let probe = gtk::Label::new(None);
    let width = |choice: &ChoiceView| {
        f64::from(probe.create_pango_layout(Some(choice.label)).pixel_size().0)
    };
    let widest = choices.iter().map(width).fold(0.0, f64::max);
    choices.len() as f64 * (widest / scale + AROUND) <= WIDTH
}
