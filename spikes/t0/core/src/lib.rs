//! Spike T0: what both GUI builds share, so the comparison measures only the toolkit code.

pub mod drawing;
pub mod model;
pub mod palette;

pub use drawing::{Drawing, Hotspot, Side};
pub use model::*;
pub use palette::{Palette, Rgba, DARK, LIGHT};
