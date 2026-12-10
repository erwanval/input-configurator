//! The GUI (ADR 0011): Slint markup in `ui/`, the logic here.

#[allow(missing_debug_implementations, clippy::todo)] // Slint's generated code: no Debug, a `todo!` for Rust-embedded components.
mod generated {
    slint::include_modules!();
}

pub mod activate;
pub mod app;
pub mod bulk;
pub mod capture;
pub mod client;
pub mod draft;
pub mod edit;
pub mod editor;
pub mod install;
pub mod keylist;
pub mod labels;
pub mod layout;
pub mod macros;
pub mod portal;
pub mod prefs;
pub mod recovery;
pub mod rows;
pub mod sharing;
pub mod system;
pub mod view;

pub use generated::*;
