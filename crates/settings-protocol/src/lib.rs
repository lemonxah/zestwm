#[cfg(feature = "client")]
pub mod client;
mod description;
mod drawn;
mod fields;
mod keys;
mod pages;
mod registration;
#[cfg(feature = "service")]
pub mod service;
mod words;

pub use description::{
    Align, BarScreen, Bars, Button, Card, Changes, Choice, Description, Field, Group, Health,
    Input, Item, Kind, Live, Monitor, Own, PROTOCOL, Page, Piece, Sample, Sets, Shape, Step, Strip,
    Tab, Typed, View, When, is_a_colour,
};
pub use drawn::{Draw, Drawn};
pub use keys::{Pressed, Record};
pub use pages::joined;
pub use registration::{FOLDER, Registration, find, folders};
pub use words::{Word, Words};

pub const INTERFACE: &str = "org.zest.Settings1";
pub const PATH: &str = "/org/zest/Settings1";
