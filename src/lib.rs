pub mod binds;
pub mod config;
pub mod control;
pub mod displays;
pub mod focus;
mod input;
pub mod nested;
mod protocols;
mod render;
pub mod settings;
pub mod state;
pub mod tree;
pub mod windows;
mod x11;

pub(crate) fn text(error: impl ToString) -> String {
    error.to_string()
}
