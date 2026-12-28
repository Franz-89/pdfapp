//! A small layer of elements drawn by the app, sized for what this app shows.
//!
//! [`element`] is what an app describes, [`layout`] gives it a place, [`view`] keeps what
//! changes while a person uses it: focus, hover, scrolling. None of it knows Windows, so all of
//! it is tested on every system; `crate::desktop` draws it, feeds it and describes it to
//! assistive programs.

pub mod element;
pub mod geometry;
pub mod layout;
pub mod palette;
pub mod recent;
pub mod view;

pub use element::{
    Align, App, ButtonKind, Content, Element, Event, Icon, Id, Length, Look, Node, Picture, Role,
    Surface, TextStyle, Tone,
};
pub use geometry::{Point, Rect, Size, point, rect, size};
pub use layout::{Drawn, Item, Measure};
pub use palette::{Color, Palette};
pub use view::{Change, Key, View};
