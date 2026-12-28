pub mod binds;
mod blur;
mod buffers;
mod capture;
mod colour;
pub mod config;
pub mod control;
mod cursor;
pub mod displays;
mod effects;
pub mod focus;
mod graphics;
mod hdr;
pub mod headless;
mod input;
pub mod lens;
mod lock;
mod looks;
pub mod monitors;
pub mod motion;
pub mod nested;
mod panels;
pub mod picker;
mod player;
mod protocols;
mod render;
mod screencopy;
mod screenshot;
pub mod session;
pub mod settings;
mod shutdown;
pub mod state;
pub mod tree;
pub mod windows;
mod x11;

pub(crate) fn text(error: impl ToString) -> String {
    error.to_string()
}
