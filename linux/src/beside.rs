//! A click beside the elements of a grid, also where the grid does not reach.

use adw::prelude::*;

/// Calls `run` for a click in the view of a grid that is on none of its elements.
pub fn when_clicked(view: &gtk::ScrolledWindow, grid: &gtk::GridView, run: impl Fn() + 'static) {
    let click = gtk::GestureClick::new();
    let grid = grid.downgrade();
    click.connect_released(move |click, _, x, y| {
        let (Some(view), Some(grid)) = (click.widget(), grid.upgrade()) else {
            return;
        };
        // The element answers to the same click, and takes the selection.
        let grid = grid.upcast::<gtk::Widget>();
        let mut under = view.pick(x, y, gtk::PickFlags::DEFAULT);
        while let Some(widget) = under {
            under = widget.parent();
            if under.as_ref() == Some(&grid) {
                return;
            }
        }
        run();
    });
    view.add_controller(click);
}
