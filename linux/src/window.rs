//! The frame of the main window: the desk on the left, the panel of the tools on the right.

use adw::prelude::*;
use gtk::accessible::Property;
use gtk::glib;
use pdfapp_core::{APP_NAME, Lang, texts};

/// The size the window opens at and the smallest it can be, as in the Mac app.
const DEFAULT_SIZE: (i32, i32) = (960, 640);
const MINIMUM_SIZE: (i32, i32) = (720, 540);
/// The width of the panel. It grows with the size of the text of the system.
const PANEL_WIDTH: f64 = 300.0;

pub fn open(application: &adw::Application, lang: Lang) -> adw::ApplicationWindow {
    let desk = desk(lang);
    let desk_view = adw::ToolbarView::new();
    desk_view.add_top_bar(&adw::HeaderBar::new());
    desk_view.set_content(Some(&desk));

    let split = adw::OverlaySplitView::builder()
        .content(&desk_view)
        .sidebar(&panel(lang))
        .sidebar_position(gtk::PackType::End)
        .min_sidebar_width(PANEL_WIDTH)
        .max_sidebar_width(PANEL_WIDTH)
        .build();

    let window = adw::ApplicationWindow::builder()
        .application(application)
        .title(APP_NAME)
        .default_width(DEFAULT_SIZE.0)
        .default_height(DEFAULT_SIZE.1)
        .width_request(MINIMUM_SIZE.0)
        .height_request(MINIMUM_SIZE.1)
        .content(&split)
        .build();
    window.present();
    // The keyboard starts on the documents, not on the first button of the window.
    desk.grab_focus();
    window
}

/// Where the documents will be. Empty, it says what can be put there.
fn desk(lang: Lang) -> gtk::Box {
    let empty = adw::StatusPage::builder()
        .icon_name("x-office-document-symbolic")
        .title(texts::get(lang, "app.empty.any"))
        // The description is read as markup.
        .description(glib::markup_escape_text(texts::get(
            lang,
            "app.empty.detail",
        )))
        .vexpand(true)
        .hexpand(true)
        .build();
    let desk = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .focusable(true)
        .accessible_role(gtk::AccessibleRole::Group)
        .css_classes(["desk"])
        .build();
    desk.update_property(&[Property::Label(texts::get(lang, "app.desk"))]);
    desk.append(&empty);
    desk
}

/// The search and, under it, the list of the tools.
fn panel(lang: Lang) -> adw::ToolbarView {
    let search = gtk::SearchEntry::builder()
        .placeholder_text(texts::get(lang, "app.search"))
        .hexpand(true)
        .build();
    search.update_property(&[Property::Label(texts::get(lang, "app.search"))]);
    let header = adw::HeaderBar::builder().title_widget(&search).build();

    let tools = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["navigation-sidebar"])
        .build();
    tools.update_property(&[Property::Label(texts::get(lang, "app.tools"))]);
    let scrolled = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&tools)
        .build();

    let panel = adw::ToolbarView::new();
    panel.add_top_bar(&header);
    panel.set_content(Some(&scrolled));
    panel
}
