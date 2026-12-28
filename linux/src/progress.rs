//! How far the job is, and the button that stops it.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::accessible::Property;

use crate::panel::{Page, wide_button, words};
use crate::session::Session;

/// How often a screen reader says how far the job is. The bar alone is not read by Orca.
const TOLD_EVERY: Duration = Duration::from_secs(10);

pub struct ProgressPage {
    page: Page,
    session: Rc<Session>,
    percent: gtk::Label,
    bar: gtk::ProgressBar,
    stop: gtk::Button,
    told: Cell<Instant>,
}

impl ProgressPage {
    pub fn new(session: &Rc<Session>) -> ProgressPage {
        let name = session
            .read(|desk| desk.tool().map(|tool| tool.name))
            .unwrap_or_default();
        let page = Page::new(name, None);
        let percent = words("", &["percent", "numeric"]);
        let bar = gtk::ProgressBar::new();
        bar.update_property(&[Property::Label(name)]);
        let column = gtk::Box::new(gtk::Orientation::Vertical, 10);
        column.append(&percent);
        column.append(&bar);
        let originals = session.text("app.progress.originals");
        column.append(&words(originals, &["caption", "dim-label"]));
        page.body.append(&column);
        let stop = wide_button(session.text("app.action.stop"), false);
        stop.set_action_name(Some("win.stop"));
        page.footer.append(&stop);
        let progress = ProgressPage {
            page,
            session: session.clone(),
            percent,
            bar,
            stop,
            told: Cell::new(Instant::now()),
        };
        progress.refresh();
        progress
    }

    pub fn root(&self) -> gtk::Widget {
        self.page.root.clone().upcast()
    }

    pub fn take_focus(&self) {
        self.stop.grab_focus();
    }

    pub fn refresh(&self) {
        let (progress, is_stopping) = self
            .session
            .read(|desk| (desk.progress(), desk.is_stopping()));
        self.bar.set_fraction(progress);
        // Rounded down: 100% must mean that nothing is left.
        let percent = format!("{:.0}%", (progress * 100.0).floor());
        self.percent.set_label(&percent);
        if !is_stopping && self.told.get().elapsed() >= TOLD_EVERY {
            self.told.set(Instant::now());
            self.stop
                .announce(&percent, gtk::AccessibleAnnouncementPriority::Medium);
        }
        if is_stopping {
            let words = self.session.text("app.progress.stopping");
            if let Some(label) = self.stop.child().and_downcast::<gtk::Label>() {
                label.set_label(words);
            }
            self.stop.update_property(&[Property::Label(words)]);
        }
    }
}
