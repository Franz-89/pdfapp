//! The sliders: where the pointer and the keys take them. The app decides whether they stay there.

use super::dragging::Drag;
use super::{Key, View};
use crate::ui::app::Event;
use crate::ui::element::{Element, Id, Slider};
use crate::ui::geometry::Rect;
use crate::ui::layout::metrics::THUMB;

/// Where the middle of the thumb can go.
pub fn slider_track(place: Rect) -> (f32, f32) {
    (place.x + THUMB / 2.0, (place.width - THUMB).max(1.0))
}

impl View {
    /// It is being dragged.
    pub(super) fn slides(&self, id: &Id) -> bool {
        matches!(&self.drag, Some(Drag::Slider(dragged)) if dragged == id)
    }

    fn slide(&mut self, id: &Id, slider: Slider, to: f32) {
        let to = to.clamp(slider.least, slider.most);
        if to != slider.value {
            self.events.push(Event::Slid(id.clone(), to));
        }
        self.redraw = true;
    }

    pub(super) fn slide_to(&mut self, id: &Id, x: f32) {
        let item = self.item(id);
        let slider = item.and_then(|item| Some((item.rect, *item.element()?.as_slider()?)));
        if let Some((place, slider)) = slider {
            let (start, length) = slider_track(place);
            self.slide(id, slider, slider.at((x - start) / length));
        }
    }

    pub(super) fn slide_with(&mut self, key: Key) -> bool {
        let Some(id) = self.focus.clone() else {
            return false;
        };
        let Some(slider) = self.element(&id).and_then(Element::as_slider).copied() else {
            return false;
        };
        let step = slider.step();
        let to = match key {
            Key::Left | Key::Down => slider.value - step,
            Key::Right | Key::Up => slider.value + step,
            Key::PageDown => slider.value - 5.0 * step,
            Key::PageUp => slider.value + 5.0 * step,
            Key::Home => slider.least,
            Key::End => slider.most,
            _ => return false,
        };
        self.by_keyboard = true;
        self.slide(&id, slider, to);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::app::{App, Held};
    use super::super::super::geometry::{point, size};
    use super::super::super::layout::tests::Typewriter;
    use super::super::super::node::{Length, Node};
    use super::*;

    struct Volume(f32);

    impl App for Volume {
        fn title(&self) -> String {
            "Volume".into()
        }

        fn view(&self) -> Node {
            let slider = Slider {
                value: self.0,
                least: 0.0,
                most: 200.0,
            };
            let slider = Node::slider("volume", "Volume", slider);
            Node::column(vec![slider.width(Length::Fixed(220.0))])
        }

        fn handle(&mut self, event: Event) {
            if let Event::Slid(_, to) = event {
                self.0 = to;
            }
        }
    }

    fn settle(app: &mut Volume, view: &mut View) -> f32 {
        for event in view.take_events() {
            app.handle(event);
        }
        view.show(app, size(300.0, 100.0), &mut Typewriter);
        app.0
    }

    #[test]
    fn it_follows_the_pointer_and_the_keys() {
        let (mut app, mut view) = (Volume(50.0), View::new());
        settle(&mut app, &mut view);
        view.pointer_down(point(110.0, 10.0), Held::default());
        assert_eq!(settle(&mut app, &mut view), 100.0);
        view.pointer_moved(point(160.0, 90.0), Held::default());
        assert_eq!(settle(&mut app, &mut view), 150.0);
        view.pointer_moved(point(900.0, 10.0), Held::default());
        assert_eq!(settle(&mut app, &mut view), 200.0);
        view.pointer_up(point(900.0, 10.0), Held::default());
        view.pointer_moved(point(20.0, 10.0), Held::default());
        assert_eq!(settle(&mut app, &mut view), 200.0);

        assert_eq!(view.focus(), Some(&"volume".into()));
        for (key, value) in [
            (Key::Left, 190.0),
            (Key::PageDown, 140.0),
            (Key::Up, 150.0),
            (Key::Home, 0.0),
            (Key::Down, 0.0),
            (Key::End, 200.0),
        ] {
            assert!(view.key_down(key, Held::default()));
            assert_eq!(settle(&mut app, &mut view), value, "{key:?}");
        }
    }
}
