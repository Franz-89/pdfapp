//! The list of the tools, in groups, with those that match the search.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::accessible::Property;
use pdfapp_core::ToolId;
use pdfapp_desk::{ToolGroup, ToolView};
use pdfapp_linux::icons;

use crate::session::Session;

pub struct ToolsPage {
    pub root: gtk::ScrolledWindow,
    session: Rc<Session>,
    list: gtk::ListBox,
    nothing: gtk::Label,
    shown: RefCell<Vec<ToolGroup>>,
}

impl ToolsPage {
    pub fn new(session: &Rc<Session>) -> Rc<ToolsPage> {
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["navigation-sidebar", "tools"])
            .build();
        list.update_property(&[Property::Label(session.text("app.tools"))]);
        let nothing = gtk::Label::builder()
            .label(session.text("app.search.nothing"))
            .css_classes(["dim-label"])
            .margin_top(24)
            .wrap(true)
            .justify(gtk::Justification::Center)
            .build();
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        column.append(&list);
        column.append(&nothing);
        let root = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&column)
            .build();
        let page = Rc::new(ToolsPage {
            root,
            session: session.clone(),
            list,
            nothing,
            shown: RefCell::default(),
        });
        let this = Rc::downgrade(&page);
        page.list.connect_row_activated(move |_, row| {
            if let Some(page) = this.upgrade() {
                page.choose(row.index());
            }
        });
        page.refresh();
        page
    }

    pub fn refresh(&self) {
        let groups = self.session.read(|desk| desk.offered_tools());
        if *self.shown.borrow() == groups && !groups.is_empty() {
            return;
        }
        self.nothing.set_visible(groups.is_empty());
        self.list.set_visible(!groups.is_empty());
        self.list.remove_all();
        let tools = groups.iter().flat_map(|group| &group.tools);
        tools.for_each(|tool| self.list.append(&row(tool)));
        self.shown.replace(groups);
        self.put_headers();
    }

    /// The title of a group is over its first tool.
    fn put_headers(&self) {
        let groups = self.shown.borrow().clone();
        let first_of = move |index: i32| -> Option<&'static str> {
            let mut first = 0;
            for group in &groups {
                if first == index {
                    return group.title;
                }
                first += group.tools.len() as i32;
            }
            None
        };
        self.list.set_header_func(move |row, _| {
            let title = first_of(row.index()).map(|title| {
                gtk::Label::builder()
                    .label(title)
                    .xalign(0.0)
                    .css_classes(["group"])
                    .build()
            });
            row.set_header(title.as_ref());
        });
    }

    fn choose(&self, index: i32) {
        let tool: Option<ToolId> = {
            let groups = self.shown.borrow();
            let mut tools = groups.iter().flat_map(|group| &group.tools);
            tools.nth(index.max(0) as usize).map(|tool| tool.id)
        };
        if let Some(tool) = tool {
            self.session.run(|desk| desk.choose(tool));
        }
    }

    pub fn choose_first(&self) {
        self.choose(0);
    }

    pub fn take_focus(&self) {
        if let Some(row) = self.list.row_at_index(0) {
            row.grab_focus();
        }
    }
}

fn row(tool: &ToolView) -> gtk::ListBoxRow {
    let icon = gtk::Image::from_icon_name(icons::of(tool.id));
    icon.add_css_class("accent");
    let name = gtk::Label::builder()
        .label(tool.name)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    line.append(&icon);
    line.append(&name);
    let row = gtk::ListBoxRow::builder()
        .child(&line)
        .tooltip_text(tool.description)
        .build();
    row.update_property(&[
        Property::Label(tool.name),
        Property::Description(tool.description),
    ]);
    row
}
