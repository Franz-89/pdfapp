//! Above the pages: the tools, and the button that saves with, in its place, how far the saving is.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::accessible::Property;
use gtk::glib;
use pdfapp_desk::editor::{Tool, ToolGroup, ToolItem};
use pdfapp_linux::icons;

use super::{EditorView, OFFERED};
use crate::session::Session;

/// Most documents are saved before anyone could read how far it is.
const UNNOTICED: Duration = Duration::from_millis(250);

pub struct Bar {
    pub root: gtk::Box,
    tools: gtk::Box,
    buttons: RefCell<Vec<(Tool, gtk::ToggleButton)>>,
    groups: RefCell<Vec<Group>>,
    end: gtk::Stack,
    save: gtk::Button,
    progress: gtk::ProgressBar,
    stop: gtk::Button,
    waiting: Rc<RefCell<Option<glib::SourceId>>>,
    was_running: Cell<bool>,
}

/// Several tools under one button.
struct Group {
    button: gtk::MenuButton,
    label: String,
    tools: Vec<Tool>,
}

impl Bar {
    pub fn new(session: &Rc<Session>) -> Bar {
        let tools = gtk::Box::builder()
            .spacing(6)
            .accessible_role(gtk::AccessibleRole::Toolbar)
            .build();
        tools.update_property(&[Property::Label(session.text("app.tools"))]);
        let label = session.text("app.editor.unsaved.save");
        let save = gtk::Button::builder()
            .label(label)
            .action_name("win.save")
            .tooltip_text(crate::commands::tooltip(session, "save"))
            .css_classes(["suggested-action"])
            .build();
        let progress = gtk::ProgressBar::builder()
            .valign(gtk::Align::Center)
            .width_request(96)
            .build();
        progress.update_property(&[Property::Label(label)]);
        let stop = gtk::Button::builder()
            .icon_name("process-stop-symbolic")
            .action_name("win.stop")
            .tooltip_text(crate::commands::tooltip(session, "stop"))
            .css_classes(["flat"])
            .build();
        stop.update_property(&[Property::Label(session.text("app.action.stop"))]);
        let running = gtk::Box::builder().spacing(6).build();
        running.append(&progress);
        running.append(&stop);
        let end = gtk::Stack::builder().halign(gtk::Align::End).build();
        end.set_hhomogeneous(false);
        end.add_named(&save, Some("save"));
        end.add_named(&running, Some("running"));

        let root = gtk::Box::builder()
            .css_classes(["toolbar", "editor-bar"])
            .build();
        root.append(&tools);
        root.append(&gtk::Box::builder().hexpand(true).build());
        root.append(&end);
        Bar {
            root,
            tools,
            buttons: RefCell::default(),
            groups: RefCell::default(),
            end,
            save,
            progress,
            stop,
            waiting: Rc::default(),
            was_running: Cell::default(),
        }
    }

    pub fn follow(&self, view: &Rc<EditorView>) {
        // The words of the tools are known only with a document.
        let this = Rc::downgrade(view);
        self.root.connect_map(move |_| {
            if let Some(view) = this.upgrade() {
                view.bar.make_the_tools(&view);
            }
        });
    }

    fn make_the_tools(&self, view: &Rc<EditorView>) {
        let groups = view
            .session
            .read(|desk| desk.editor().map(|editor| editor.tools()));
        if !self.buttons.borrow().is_empty() {
            return;
        }
        for group in groups.unwrap_or_default() {
            let offered = |item: &ToolItem| OFFERED.contains(&item.tool);
            let tools: Vec<ToolItem> = group
                .tools
                .iter()
                .filter(|item| offered(item))
                .cloned()
                .collect();
            match &group.label {
                _ if tools.is_empty() => {}
                Some(label) => self.add_group(view, label, &tools),
                None => {
                    for item in &tools {
                        let button = self.tool_button(view, item, false);
                        self.tools.append(&button);
                    }
                }
            }
        }
        self.refresh(&view.session);
    }

    fn tool_button(
        &self,
        view: &Rc<EditorView>,
        item: &ToolItem,
        has_words: bool,
    ) -> gtk::ToggleButton {
        let button = gtk::ToggleButton::builder()
            .css_classes(["flat"])
            .tooltip_text(format!("{}\n{}", item.label, item.hint))
            // The keyboard stays on the pages, where the tool is used.
            .focus_on_click(false)
            .build();
        let icon = gtk::Image::from_icon_name(icons::of_editor(item.tool));
        if has_words {
            let line = gtk::Box::builder().spacing(10).build();
            line.append(&icon);
            line.append(&gtk::Label::builder().label(&item.label).xalign(0.0).build());
            button.set_child(Some(&line));
        } else {
            button.set_child(Some(&icon));
        }
        button.update_property(&[
            Property::Label(&item.label),
            Property::Description(&item.hint),
        ]);
        let (this, tool) = (Rc::downgrade(view), item.tool);
        button.connect_clicked(move |button| {
            let Some(view) = this.upgrade() else { return };
            view.confirm_typed();
            view.edit(|editor| editor.choose_tool(tool));
            if let Some(menu) = button.ancestor(gtk::Popover::static_type()) {
                menu.downcast::<gtk::Popover>().unwrap().popdown();
            }
            view.take_the_keyboard();
        });
        self.buttons.borrow_mut().push((tool, button.clone()));
        button
    }

    fn add_group(&self, view: &Rc<EditorView>, label: &str, tools: &[ToolItem]) {
        let column = gtk::Box::new(gtk::Orientation::Vertical, 2);
        for item in tools {
            column.append(&self.tool_button(view, item, true));
        }
        let menu = gtk::Popover::builder().child(&column).build();
        let button = gtk::MenuButton::builder()
            .popover(&menu)
            .always_show_arrow(true)
            .css_classes(["flat"])
            .build();
        let (this, opener) = (Rc::downgrade(view), button.downgrade());
        menu.connect_closed(move |_| {
            if let (Some(view), Some(button)) = (this.upgrade(), opener.upgrade()) {
                view.after_a_menu(&button);
            }
        });
        self.tools.append(&button);
        self.groups.borrow_mut().push(Group {
            button,
            label: label.to_owned(),
            tools: tools.iter().map(|item| item.tool).collect(),
        });
    }

    /// Which tool is chosen, and whether there is something to save.
    pub fn refresh(&self, session: &Session) {
        let shown = session.read(|desk| {
            let editor = desk.editor()?;
            Some((editor.tool(), editor.tools(), desk.what_is_missing()))
        });
        let Some((chosen, groups, missing)) = shown else {
            return;
        };
        for (tool, button) in &*self.buttons.borrow() {
            if button.is_active() != (*tool == chosen) {
                button.set_active(*tool == chosen);
            }
        }
        for group in &*self.groups.borrow() {
            let is_chosen = group.tools.contains(&chosen);
            let shown = if is_chosen { chosen } else { group.tools[0] };
            // Setting the same one again makes it anew, and tells a screen reader so.
            let icon = icons::of_editor(shown);
            if group.button.icon_name().as_deref() != Some(icon) {
                group.button.set_icon_name(icon);
            }
            let label = match is_chosen {
                true => name_of(&groups, chosen).map(|name| format!("{}: {name}", group.label)),
                false => None,
            };
            let label = label.unwrap_or_else(|| group.label.clone());
            group.button.set_tooltip_text(Some(&label));
            group.button.update_property(&[Property::Label(&label)]);
            match is_chosen {
                true => group.button.add_css_class("chosen"),
                false => group.button.remove_css_class("chosen"),
            }
        }
        let words = crate::commands::tooltip(session, "save");
        let words = match missing {
            Some(missing) => format!("{words}\n{missing}"),
            None => words,
        };
        self.save.set_tooltip_text(Some(&words));
    }

    pub fn show_progress(&self, session: &Session) {
        let is_running = EditorView::is_running(session);
        if is_running {
            let (progress, is_stopping) =
                session.read(|desk| (desk.progress(), desk.is_stopping()));
            self.progress.set_fraction(progress);
            self.stop.set_sensitive(!is_stopping);
        }
        if self.was_running.replace(is_running) == is_running {
            return;
        }
        if let Some(waiting) = self.waiting.take() {
            waiting.remove();
        }
        if !is_running {
            self.end.set_visible_child_name("save");
            return;
        }
        let (end, waiting) = (self.end.clone(), self.waiting.clone());
        let show = glib::timeout_add_local_once(UNNOTICED, move || {
            waiting.take();
            end.set_visible_child_name("running");
        });
        self.waiting.replace(Some(show));
    }
}

fn name_of(groups: &[ToolGroup], tool: Tool) -> Option<String> {
    let mut items = groups.iter().flat_map(|group| &group.tools);
    let item = items.find(|item| item.tool == tool)?;
    Some(item.label.clone())
}
