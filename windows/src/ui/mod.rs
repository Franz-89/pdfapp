//! A small layer of elements drawn by the app, sized for what this app shows.
//!
//! [`node`] is what an app describes, [`layout`] gives it a place, [`view`] keeps what
//! changes while a person uses it: focus, hover, scrolling. None of it knows Windows, so all of
//! it is tested on every system; `crate::desktop` draws it, feeds it and describes it to
//! assistive programs.

pub mod app;
pub mod board;
pub mod element;
pub mod geometry;
pub mod grid;
pub mod icons;
pub mod layout;
pub mod node;
pub mod palette;
pub mod parts;
pub mod recent;
pub mod tip;
pub mod view;

pub use app::{
    App, Copied, DropKind, Ending, Event, Held, MenuItem, MenuPlace, Moved, News, Pasted, Pen, Put,
    Room, Shortcut, ShortcutKey, Sight, Sweep, Task, Typed,
};
pub use board::{Board, Hand, Seen};
pub use element::{
    Button, ButtonKind, Cell, Content, Element, Id, Landmark, Look, Marks, Mood, Page, Picture,
    Role, Shared, Sheet, Slider, Surface, TextStyle, Tone,
};
pub use geometry::{Point, Rect, Size, point, rect, size};
pub use grid::{Dragging, Grid, GridPlan, Keys, Sheets};
pub use icons::Icon;
pub use layout::{Drawn, Item, Measure};
pub use node::{Align, Length, Node, Slot};
pub use palette::{Color, Palette};
pub use view::{Change, Key, Source, View};
