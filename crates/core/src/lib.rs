//! The remapping engine: a pure state machine (SPEC §6.2, ADR 0016).
//!
//! Events and the current time go in; outputs, commands and the next deadline come out.
//! No threads, clock, files or devices (ADR 0013).

pub mod dpi;
pub mod emergency;
pub mod engine;
pub mod recorder;
pub mod resolve;
pub mod session;
