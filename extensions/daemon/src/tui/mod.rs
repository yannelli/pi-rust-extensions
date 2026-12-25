//! The session browser: `pi-rust-ext daemon` in a terminal, and `/daemon` in pi.

mod driver;
pub mod model;
pub mod panel;
mod render;
pub mod settings;
mod terminal;

pub use terminal::browse;
