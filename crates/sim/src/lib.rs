//! The device simulator and recorder (ADR 0012).
//!
//! - `record`: a device description from a real device. Read-only, safe on the author's desktop.
//! - `play` and `create`: simulated devices through uinput. Only in a test VM, never on the
//!   author's desktop (AGENTS.md Safety): `guard` refuses anywhere else.
//! - `watch`: the key events of simulated and own virtual devices, in a test VM only.

pub mod client;
pub mod description;
pub mod firmware;
pub mod guard;
pub mod gui_record;
pub mod gui_request;
pub mod gui_stream;
pub mod live;
pub mod record;
pub mod scenario;
pub mod settle;
pub mod uhid;
pub mod watch;
