//! Device definitions (ADR 0018): the shipped files, the format they share with stored generic
//! types, how a node gets its role, and generic type ids.
//!
//! Drawings (SVG) come with the GUI work. No I/O: shipped files are embedded (ADR 0013).

mod bus;
mod definition;
mod generic;
mod shipped;
mod virtual_device;
mod virtual_pad;

pub use bus::Bus;
pub use definition::{
    Capability, Definition, DefinitionError, Dpi, InputDef, Kind, Match, NodeFacts, RoleSpec,
    Variant,
};
pub use generic::{generic_roles, generic_type_id};
pub use shipped::{shipped, shipped_for, shipped_virtual_pad};
pub use virtual_device::{BUS_VIRTUAL, OWN_PHYS, VirtualDevice};
pub use virtual_pad::{AxisDef, VirtualPad};

/// The one format version of every file (ADR 0015).
pub const FORMAT_VERSION: u32 = 1;
