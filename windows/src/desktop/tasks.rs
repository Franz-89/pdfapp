//! What the app asks of Windows.

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, PostMessageW};

use super::{Shell, TIMER_WAIT, WM_PERFORM, automation, choose, menu, open};
use crate::ui::{Event, MenuItem, MenuPlace, Task};

impl Shell {
    /// Does at once what is quick, and leaves the rest for when nothing is in progress.
    pub(super) fn begin_tasks(&self) {
        let tasks = self.app.borrow_mut().take_tasks();
        let mut said = None;
        for task in tasks {
            match task {
                Task::Focus(id) => self.change_only(|view| {
                    view.set_focus(&id);
                }),
                Task::Show(id) => self.change_only(|view| view.show_cell(&id)),
                // One after the other they would not be heard.
                Task::Say(words) => said = Some(words),
                Task::Enter => self.change_only(crate::ui::View::enter),
                Task::StartAgain(grid) => self.change_only(|view| view.start_again(&grid)),
                Task::Wait(time) => {
                    self.set_timer(TIMER_WAIT, Some(time.as_millis() as u32));
                }
                Task::Open(files) => open::open(files, self.inbox.clone()),
                Task::ShowInFolder(files) => open::show_in_folder(files, self.inbox.clone()),
                Task::ChooseFiles(kinds) => {
                    choose::files(self.window(), kinds, self.inbox.clone());
                }
                Task::ChooseFolder { start, button } => {
                    choose::folder(self.window(), start, button, self.inbox.clone());
                }
                Task::Menu(..) | Task::Leave => self.perform_later(task),
            }
        }
        if let Some(words) = said {
            automation::say(&self.this, &words);
        }
    }

    fn perform_later(&self, task: Task) {
        self.pending.borrow_mut().push_back(task);
        // SAFETY: a message to a window of ours.
        let _ = unsafe { PostMessageW(Some(self.window()), WM_PERFORM, WPARAM(0), LPARAM(0)) };
    }

    pub(super) fn leave(&self) {
        self.perform_later(Task::Leave);
    }

    fn change_only(&self, how: impl FnOnce(&mut crate::ui::View)) {
        how(&mut self.view.borrow_mut());
        self.apply();
    }

    pub(super) fn perform(&self) {
        let task = self.pending.borrow_mut().pop_front();
        match task {
            Some(Task::Menu(items, place)) => self.open_menu(&items, &place),
            Some(Task::Leave) => {
                // SAFETY: a window of ours, on its thread, and nothing is borrowed.
                let _ = unsafe { DestroyWindow(self.window()) };
            }
            _ => {}
        }
    }

    fn open_menu(&self, items: &[MenuItem], place: &MenuPlace) {
        let anchor = match place {
            MenuPlace::Pointer => None,
            MenuPlace::At(id) => self.view().item(id).map(|item| {
                let visible = item.visible();
                // On something in a grid it opens over it, and under anything else.
                if id.as_cell().is_some() {
                    let middle = visible.center();
                    crate::ui::rect(middle.x, middle.y, 0.0, 0.0)
                } else {
                    visible
                }
            }),
        };
        let picked = menu::open(self.window(), items, anchor, self.scale());
        if let Some(number) = picked {
            self.tell(Event::MenuPicked(number));
        }
    }
}
