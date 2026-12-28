#[cfg(feature = "client")]
pub mod client;
mod description;
mod fields;
mod registration;
#[cfg(feature = "service")]
pub mod service;

pub use description::{
    Changes, Choice, Description, Field, Group, Kind, Monitor, PROTOCOL, Page, is_a_colour,
};
pub use registration::{FOLDER, Registration, find, folders};

pub const INTERFACE: &str = "org.zest.Settings1";
pub const PATH: &str = "/org/zest/Settings1";
