//! Where the results go: beside the originals, or in a folder.

use std::rc::Rc;

use adw::prelude::*;
use pdfapp_linux::icons;

use crate::field::rows;
use crate::files::choose_folder;
use crate::session::Session;

pub struct DestinationRow {
    pub root: gtk::ListBox,
    session: Rc<Session>,
    row: adw::ActionRow,
    warning: gtk::Image,
    beside: gtk::Button,
}

impl DestinationRow {
    pub fn new(session: &Rc<Session>) -> DestinationRow {
        let row = adw::ActionRow::builder()
            .title(session.text("app.destination"))
            .title_lines(1)
            .subtitle_lines(2)
            .activatable(true)
            // A name may look like markup.
            .use_markup(false)
            .css_classes(["property"])
            .build();
        let warning = gtk::Image::builder()
            .icon_name(icons::WARNING)
            .css_classes(["warning"])
            .visible(false)
            .build();
        let beside = gtk::Button::builder()
            .icon_name("edit-undo-symbolic")
            .tooltip_text(session.text("app.destination.beside"))
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .build();
        let folder = gtk::Image::from_icon_name("folder-open-symbolic");
        row.add_suffix(&warning);
        row.add_suffix(&beside);
        row.add_suffix(&folder);

        let this = session.clone();
        row.connect_activated(move |row| choose_folder(row, &this, |_| {}));
        // Otherwise Return would press the button that starts.
        let keys = gtk::ShortcutController::new();
        let open = gtk::CallbackAction::new(|row, _| {
            row.activate();
            gtk::glib::Propagation::Stop
        });
        let trigger = gtk::ShortcutTrigger::parse_string("Return|KP_Enter");
        keys.add_shortcut(gtk::Shortcut::new(trigger, Some(open)));
        row.add_controller(keys);
        let this = session.clone();
        beside.connect_clicked(move |_| this.run(|desk| desk.set_destination(None)));
        let root = rows();
        root.append(&row);
        let destination = DestinationRow {
            root,
            session: session.clone(),
            row,
            warning,
            beside,
        };
        destination.refresh();
        destination
    }

    pub fn refresh(&self) {
        let folder = self.session.read(|desk| desk.destination());
        // Beside a file that is seen only through the portal there is no place.
        let is_unknown = self.session.needs_destination();
        let name = match &folder {
            Some(folder) => folder.name.as_str(),
            None if is_unknown => self.session.text("app.destination.choose"),
            None => self.session.text("app.destination.beside"),
        };
        self.row.set_subtitle(name);
        let path = folder
            .as_ref()
            .map(|folder| folder.folder.to_string_lossy());
        self.row.set_tooltip_text(path.as_deref());
        self.beside.set_visible(folder.is_some());
        self.warning
            .set_visible(folder.is_some_and(|folder| folder.is_missing));
    }
}
