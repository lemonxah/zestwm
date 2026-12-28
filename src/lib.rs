pub mod binds;
mod buffers;
mod capture;
pub mod config;
pub mod control;
mod cursor;
pub mod displays;
pub mod focus;
mod graphics;
pub mod headless;
mod input;
pub mod lens;
mod lock;
pub mod monitors;
pub mod nested;
mod panels;
pub mod picker;
mod player;
mod protocols;
mod render;
mod screenshot;
pub mod session;
pub mod settings;
pub mod state;
pub mod tree;
pub mod windows;
mod x11;

pub(crate) fn text(error: impl ToString) -> String {
    error.to_string()
}
