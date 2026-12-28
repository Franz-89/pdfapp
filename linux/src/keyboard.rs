//! What has the keyboard in the window, also while the window itself does not have it.
//!
//! On Wayland a window loses the keyboard as soon as something is dragged, and when another one is
//! in front. GTK then says that nothing in it has the focus (`focus_child`, `has_focus`), but the
//! window still knows who gets it back: asking for the first, a change made in the meantime would
//! leave the keyboard on whatever comes first in the window.

use adw::prelude::*;

/// The child of `container` that has the keyboard, or that has inside what has it.
pub fn holder(container: &impl IsA<gtk::Widget>) -> Option<gtk::Widget> {
    let container = container.upcast_ref::<gtk::Widget>();
    let mut inside = container.root()?.focus()?;
    loop {
        let parent = inside.parent()?;
        if &parent == container {
            return Some(inside);
        }
        inside = parent;
    }
}

/// Gives the keyboard to the element of `grid` at `place`. `elements` are those that the grid has
/// made, with what they show.
pub fn give<'a>(
    grid: &gtk::GridView,
    place: u32,
    elements: impl IntoIterator<Item = (&'a gtk::ListItem, &'a gtk::Box)>,
) {
    grid.scroll_to(place, gtk::ListScrollFlags::FOCUS, None);
    // From outside, or while the window does not have the keyboard, the grid does not give it
    // where it is told. One that is on its way out may still say that it is at this place, but it
    // is not on the screen and does not take the keyboard.
    let _ = elements
        .into_iter()
        .filter(|(item, _)| item.position() == place)
        .filter_map(|(_, shown)| shown.parent())
        .any(|element| element.grab_focus());
}
