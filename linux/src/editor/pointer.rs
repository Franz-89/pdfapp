//! The mouse, the touchpad, the fingers and the pen on the canvas: they are passed on to the editor.
//!
//! The mouse, a pen and one finger do the same. Two fingers scroll and zoom: when the second comes, what
//! the first was doing is given up. A touchpad scrolls on after the fingers have left it.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::{gdk, glib, graphene};
use pdfapp_desk::editor::{Cursor, Editor, Modifiers, Pointer};
use pdfapp_page::Point;

use super::EditorView;

/// A notch of a wheel, in units of the window.
const NOTCH: f64 = 60.0;
/// How fast it slows down after two fingers have left the touchpad, as GTK does it in its lists.
const FRICTION: f64 = 4.0;
/// Slower than this it has stopped, in units a second.
const STILL: f64 = 10.0;

#[derive(Default)]
pub struct Hand {
    /// Where the pointer was seen last, in the widget.
    at: Cell<(f64, f64)>,
    is_pressed: Cell<bool>,
    /// By a finger, and not by a pen or a mouse: what one began is not for the other.
    is_finger: Cell<bool>,
    fingers: RefCell<Fingers>,
    /// The frame clock is asked for while something is pressed or still scrolls.
    clock: RefCell<Option<gtk::TickCallbackId>>,
    /// Going on by itself, in units a second, and when it was looked at last.
    speed: Cell<(f64, f64)>,
    last: Cell<i64>,
}

pub fn held(state: gdk::ModifierType) -> Modifiers {
    Modifiers {
        shift: state.contains(gdk::ModifierType::SHIFT_MASK),
        primary: state.contains(gdk::ModifierType::CONTROL_MASK),
        alt: state.contains(gdk::ModifierType::ALT_MASK),
    }
}

fn pointer(view: &EditorView, x: f64, y: f64, state: gdk::ModifierType) -> Pointer {
    let at = view.canvas.to_editor(x, y);
    Pointer {
        held: held(state),
        ..Pointer::new(at.x, at.y)
    }
}

pub fn follow(view: &Rc<EditorView>) {
    count_the_fingers(view);
    follow_the_press(view);
    follow_the_wheel(view);
    follow_two_fingers(view);
    open_the_menu(view);
    paste_with_the_middle_button(view);

    let motion = gtk::EventControllerMotion::new();
    let this = Rc::downgrade(view);
    motion.connect_motion(move |_, x, y| {
        if let Some(view) = this.upgrade() {
            view.hand.at.set((x, y));
            show_the_cursor(&view);
        }
    });
    view.canvas.add_controller(motion);
}

/// Says what a press would do here.
pub fn show_the_cursor(view: &EditorView) {
    let (x, y) = view.hand.at.get();
    let at = view.canvas.to_editor(x, y);
    let cursor = view.session.read(|desk| Some(desk.editor()?.cursor(at)));
    let name = match cursor.unwrap_or(Cursor::Arrow) {
        Cursor::Arrow => "default",
        Cursor::Move => "move",
        Cursor::Text => "text",
        Cursor::Cross => "crosshair",
        // There is none for turning in the themes of the systems.
        Cursor::Rotate => "grab",
        Cursor::Resize(angle) => {
            let ways = ["ew-resize", "nwse-resize", "ns-resize", "nesw-resize"];
            ways[(angle.rem_euclid(180.0) / 45.0).round() as usize % 4]
        }
    };
    let is_same = view.canvas.cursor().and_then(|cursor| cursor.name());
    if is_same.as_deref() != Some(name) {
        view.canvas.set_cursor_from_name(Some(name));
    }
}

/// Before the gestures: they do not say when a finger that they do not follow comes.
fn count_the_fingers(view: &Rc<EditorView>) {
    let events = gtk::EventControllerLegacy::new();
    events.set_propagation_phase(gtk::PropagationPhase::Capture);
    let this = Rc::downgrade(view);
    events.connect_event(move |_, event| {
        let Some(view) = this.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let hand = &view.hand;
        match event.event_type() {
            gdk::EventType::TouchBegin => {
                let is_first = event
                    .downcast_ref::<gdk::TouchEvent>()
                    .is_some_and(gdk::TouchEvent::is_emulating_pointer);
                let are_two = hand.fingers.borrow_mut().comes(finger_of(event), is_first);
                // A hand leaning on the screen takes nothing from the pen that it holds.
                if are_two && hand.is_finger.get() {
                    give_up(&view);
                }
            }
            gdk::EventType::TouchEnd | gdk::EventType::TouchCancel => {
                let is_last = hand.fingers.borrow_mut().goes(finger_of(event));
                if is_last {
                    // The gestures still have to hear that the last one has gone.
                    let this = Rc::downgrade(&view);
                    glib::idle_add_local_once(move || {
                        if let Some(view) = this.upgrade() {
                            view.hand.fingers.borrow_mut().rest();
                        }
                    });
                }
            }
            _ => {}
        }
        glib::Propagation::Proceed
    });
    view.canvas.add_controller(events);
}

fn follow_the_press(view: &Rc<EditorView>) {
    // One counts the clicks, the other follows the pointer also out of the canvas.
    let click = gtk::GestureClick::builder()
        .button(gdk::BUTTON_PRIMARY)
        .build();
    let drag = gtk::GestureDrag::builder()
        .button(gdk::BUTTON_PRIMARY)
        .build();
    let this = Rc::downgrade(view);
    click.connect_pressed(move |click, clicks, x, y| {
        let is_finger = is_finger(click);
        let is_free = |view: &Rc<EditorView>| !(is_finger && view.hand.fingers.borrow().were_two);
        let Some(view) = this.upgrade().filter(is_free) else {
            return;
        };
        stop_scrolling(&view);
        view.confirm_typed();
        view.take_the_keyboard();
        view.hand.at.set((x, y));
        if clicks == 2 && is_finger {
            let at = view.canvas.to_editor(x, y);
            if view.edit(|editor| editor.double_tap(at)) {
                return;
            }
        }
        view.hand.is_pressed.set(true);
        view.hand.is_finger.set(is_finger);
        let pressed = Pointer {
            clicks: clicks.max(1) as u32,
            ..pointer(&view, x, y, click.current_event_state())
        };
        view.edit(|editor| editor.press(pressed));
        watch(&view);
    });
    let this = Rc::downgrade(view);
    drag.connect_drag_update(move |drag, across, down| {
        let Some(view) = this.upgrade().filter(|view| view.hand.is_pressed.get()) else {
            return;
        };
        if let Some((x, y)) = drag.start_point() {
            let at = (x + across, y + down);
            view.hand.at.set(at);
            let held = drag.current_event_state();
            let mut all = places_before(&view.canvas, drag);
            all.push(at);
            let all: Vec<Pointer> = all
                .into_iter()
                .map(|(x, y)| pointer(&view, x, y, held))
                .collect();
            view.edit(|editor| editor.moved_through(&all));
        }
    });
    let this = Rc::downgrade(view);
    drag.connect_drag_end(move |drag, across, down| {
        let Some(view) = this.upgrade() else { return };
        if !view.hand.is_pressed.replace(false) {
            return;
        }
        if let Some((x, y)) = drag.start_point() {
            let released = pointer(&view, x + across, y + down, drag.current_event_state());
            view.edit(|editor| editor.release(released));
            view.give_the_selection();
            show_the_cursor(&view);
        }
    });
    let this = Rc::downgrade(view);
    drag.connect_cancel(move |drag, _| {
        let Some(view) = this.upgrade() else { return };
        // With another button pressed the hand is still there: what it was doing ends where it is.
        let event = drag.current_event();
        if event.is_some_and(|event| event.event_type() == gdk::EventType::ButtonPress) {
            return let_go(&view);
        }
        // Somebody else has it now, such as the compositor.
        give_up(&view);
    });
    view.canvas.add_controller(click.clone());
    view.canvas.add_controller(drag.clone());
    drag.group_with(&click);
}

/// GTK gives one movement for each frame. Where the pointer was between that and the one before is in its history,
/// in the places of the surface of the window: a line drawn quickly by hand needs them all. In the places of
/// the widget.
pub fn places_before(
    widget: &impl IsA<gtk::Widget>,
    gesture: &impl IsA<gtk::EventController>,
) -> Vec<(f64, f64)> {
    let event = gesture.current_event();
    let event = event.filter(|event| event.event_type() == gdk::EventType::MotionNotify);
    let (Some(event), Some(native)) = (event, widget.native()) else {
        return Vec::new();
    };
    let (left, top) = native.surface_transform();
    let place = |moment: gdk::TimeCoord| {
        let axes = moment.axes();
        let at = graphene::Point::new((axes[1] - left) as f32, (axes[2] - top) as f32);
        let at = native.compute_point(widget, &at)?;
        Some((f64::from(at.x()), f64::from(at.y())))
    };
    event.history().into_iter().filter_map(place).collect()
}

/// The fingers on the screen, by a number of each.
#[derive(Default)]
struct Fingers {
    now: HashSet<usize>,
    /// There were two, and some are still there: they no longer draw.
    were_two: bool,
}

impl Fingers {
    /// True when it is the second. A menu that opens under a finger hears that it has gone, and here nobody
    /// does. GTK says which one comes when there is no other: whatever was lost, it starts from nothing.
    fn comes(&mut self, finger: usize, is_first: bool) -> bool {
        if is_first {
            *self = Fingers::default();
        }
        self.now.insert(finger);
        let are_two = self.now.len() == 2;
        self.were_two |= are_two;
        are_two
    }

    /// True when it was the last one.
    fn goes(&mut self, finger: usize) -> bool {
        self.now.remove(&finger);
        self.now.is_empty()
    }

    /// Some time after the last one has gone.
    fn rest(&mut self) {
        self.were_two &= !self.now.is_empty();
    }
}

/// GTK has the same address for all the events of a finger.
fn finger_of(event: &gdk::Event) -> usize {
    event.event_sequence().as_ptr() as usize
}

fn is_finger(gesture: &impl IsA<gtk::EventController>) -> bool {
    let device = gesture.current_event_device();
    device.is_some_and(|device| device.source() == gdk::InputSource::Touchscreen)
}

/// The button goes up where the pointer is.
pub fn let_go(view: &EditorView) {
    if view.hand.is_pressed.replace(false) {
        let (x, y) = view.hand.at.get();
        let released = pointer(view, x, y, gdk::ModifierType::empty());
        view.edit(|editor| editor.release(released));
    }
}

/// What the pointer was doing goes back to where it was.
pub fn give_up(view: &EditorView) {
    if view.hand.is_pressed.replace(false) {
        view.edit(Editor::give_up);
    }
}

/// In a text being written the middle button puts what is selected somewhere, where it is pressed.
fn paste_with_the_middle_button(view: &Rc<EditorView>) {
    let click = gtk::GestureClick::builder()
        .button(gdk::BUTTON_MIDDLE)
        .build();
    let this = Rc::downgrade(view);
    click.connect_pressed(move |click, _, x, y| {
        let view = this.upgrade().filter(|view| view.is_writing());
        let settings = gtk::Settings::default();
        let is_usual = settings.is_some_and(|settings| settings.is_gtk_enable_primary_paste());
        let Some(view) = view.filter(|_| is_usual) else {
            return;
        };
        let at = pointer(&view, x, y, click.current_event_state());
        view.edit(|editor| {
            editor.press(at);
            editor.release(at);
        });
        // A press out of the text ends it.
        if view.is_writing() {
            view.paste_text(&view.canvas.primary_clipboard());
        }
    });
    view.canvas.add_controller(click);
}

fn open_the_menu(view: &Rc<EditorView>) {
    let click = gtk::GestureClick::builder()
        .button(gdk::BUTTON_SECONDARY)
        .build();
    let this = Rc::downgrade(view);
    click.connect_pressed(move |click, _, x, y| {
        if let Some(view) = this.upgrade() {
            // What the other button was doing ends where it is, before the menu takes the pointer.
            let_go(&view);
            click.set_state(gtk::EventSequenceState::Claimed);
            view.confirm_typed();
            view.take_the_keyboard();
            view.open_menu(Some((x, y)));
        }
    });
    view.canvas.add_controller(click);

    let press = gtk::GestureLongPress::builder().touch_only(true).build();
    let this = Rc::downgrade(view);
    press.connect_pressed(move |_, x, y| {
        if let Some(view) = this
            .upgrade()
            .filter(|view| !view.hand.fingers.borrow().were_two)
        {
            give_up(&view);
            view.open_menu(Some((x, y)));
        }
    });
    view.canvas.add_controller(press);
}

// ------------------------------------------------------------------------------------- scrolling

fn follow_the_wheel(view: &Rc<EditorView>) {
    let wheel = gtk::EventControllerScroll::new(
        gtk::EventControllerScrollFlags::BOTH_AXES | gtk::EventControllerScrollFlags::KINETIC,
    );
    let this = Rc::downgrade(view);
    wheel.connect_scroll(move |wheel, across, down| {
        let Some(view) = this.upgrade() else {
            return glib::Propagation::Proceed;
        };
        view.hand.speed.set((0.0, 0.0));
        let step = match wheel.unit() {
            gdk::ScrollUnit::Wheel => NOTCH,
            _ => 1.0,
        };
        let (x, y) = view.hand.at.get();
        let at = view.canvas.to_editor(x, y);
        let held = held(wheel.current_event_state());
        view.edit(|editor| editor.wheel(across * step, down * step, at, held));
        show_the_cursor(&view);
        glib::Propagation::Stop
    });
    let this = Rc::downgrade(view);
    wheel.connect_decelerate(move |wheel, across, down| {
        let is_zoom = held(wheel.current_event_state()).primary;
        if let Some(view) = this.upgrade().filter(|_| !is_zoom) {
            view.hand.speed.set((across, down));
            watch(&view);
        }
    });
    view.canvas.add_controller(wheel);
}

fn stop_scrolling(view: &EditorView) {
    view.hand.speed.set((0.0, 0.0));
}

/// At every frame of the screen, as long as there is something to do: what is dragged out of the window
/// scrolls it, and so does the touchpad that has just been left.
fn watch(view: &Rc<EditorView>) {
    let hand = &view.hand;
    if hand.clock.borrow().is_some() {
        return;
    }
    hand.last.set(0);
    let this = Rc::downgrade(view);
    let clock = view
        .canvas
        .add_tick_callback(move |_, clock| tick(&this, clock));
    hand.clock.replace(Some(clock));
}

fn tick(view: &Weak<EditorView>, clock: &gdk::FrameClock) -> glib::ControlFlow {
    let Some(view) = view.upgrade() else {
        return glib::ControlFlow::Break;
    };
    let hand = &view.hand;
    let now = clock.frame_time();
    let before = hand.last.replace(now);
    let seconds = match before {
        0 => 0.0,
        // After something slow it does not jump.
        before => ((now - before) as f64 / 1e6).min(0.1),
    };
    if hand.is_pressed.get() {
        let by = view.session.read(|desk| {
            let editor = desk.editor();
            editor.map_or(Point::default(), |editor| editor.drag_scroll_in(seconds))
        });
        if by != Point::default() {
            view.edit(|editor| editor.scroll_by(by.x, by.y));
        }
        return glib::ControlFlow::Continue;
    }
    let (across, down) = hand.speed.get();
    if across.hypot(down) < STILL {
        hand.speed.set((0.0, 0.0));
        hand.clock.take();
        return glib::ControlFlow::Break;
    }
    view.edit(|editor| editor.scroll_by(across * seconds, down * seconds));
    let slower = (-FRICTION * seconds).exp();
    hand.speed.set((across * slower, down * slower));
    glib::ControlFlow::Continue
}

/// On a screen that is touched, and a pinch on a touchpad.
fn follow_two_fingers(view: &Rc<EditorView>) {
    let pinch = gtk::GestureZoom::new();
    let last = Rc::new(Cell::new((1.0, None::<(f64, f64)>)));
    let before = last.clone();
    let this = Rc::downgrade(view);
    pinch.connect_begin(move |pinch, _| {
        before.set((1.0, pinch.bounding_box_center()));
        if let Some(view) = this.upgrade() {
            stop_scrolling(&view);
            if view.hand.is_finger.get() {
                give_up(&view);
            }
        }
    });
    let this = Rc::downgrade(view);
    pinch.connect_scale_changed(move |pinch, scale| {
        let (Some(view), Some(center)) = (this.upgrade(), pinch.bounding_box_center()) else {
            return;
        };
        let (scale_before, center_before) = last.replace((scale, Some(center)));
        // The pages do not move under a pen.
        if view.hand.is_pressed.get() {
            return;
        }
        let at = view.canvas.to_editor(center.0, center.1);
        let moved = center_before.map_or((0.0, 0.0), |before| {
            (before.0 - center.0, before.1 - center.1)
        });
        let factor = scale / scale_before;
        view.edit(|editor| {
            editor.scroll_by(moved.0, moved.1);
            if factor.is_finite() && factor > 0.0 {
                editor.zoom_by(factor, at);
            }
        });
    });
    view.canvas.add_controller(pinch);
}

#[cfg(test)]
mod tests {
    use super::Fingers;

    #[test]
    fn a_finger_that_was_lost_is_not_counted() {
        let mut fingers = Fingers::default();
        assert!(!fingers.comes(1, true));
        // A menu opens, and nobody hears that it goes. The next one is the only one.
        assert!(!fingers.comes(2, true));
        assert!(!fingers.were_two);
        assert!(fingers.goes(2));
        // The same with two of them, of which one is lost.
        assert!(!fingers.comes(3, true));
        assert!(fingers.comes(4, false));
        assert!(!fingers.goes(3));
        assert!(!fingers.comes(5, true));
        assert!(!fingers.were_two);
    }

    #[test]
    fn after_two_the_one_that_stays_does_not_draw() {
        let mut fingers = Fingers::default();
        fingers.comes(1, true);
        assert!(fingers.comes(2, false));
        assert!(!fingers.goes(1));
        fingers.rest();
        assert!(fingers.were_two);
        // Another comes in the place of the first, and they are two again.
        assert!(fingers.comes(3, false));
        fingers.goes(2);
        assert!(fingers.goes(3));
        assert!(fingers.were_two);
        fingers.rest();
        assert!(!fingers.were_two);
        // One that goes twice, or that never came.
        assert!(fingers.goes(9));
    }
}
