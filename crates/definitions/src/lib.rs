//! Device definitions (ADR 0018): the shipped files, the format they share with stored generic
//! types, how a node gets its role, and generic type ids.
//!
//! Drawings (SVG) behind the `drawings` feature, for the GUI. No I/O: shipped files are embedded
//! (ADR 0013).

mod bus;
mod convert;
mod definition;
#[cfg(feature = "drawings")]
mod drawing;
mod generic;
mod shipped;
mod virtual_device;
mod virtual_pad;

pub use bus::Bus;
pub use convert::{Conversion, Standard, convert};
pub use definition::{
    Capability, Definition, DefinitionError, Dpi, GenericNode, InputDef, Kind, Match, NodeFacts,
    RoleSpec, Variant,
};
#[cfg(feature = "drawings")]
pub use drawing::{Drawing, DrawnInput, InputKey, Shape, ShapeClass, Side, View};
pub use generic::{NodeCodes, generic_kind, generic_roles, generic_type_id};
#[cfg(feature = "drawings")]
pub use shipped::{generic_drawing, shipped_drawing};
pub use shipped::{shipped, shipped_for, shipped_source, shipped_virtual_pad};
pub use virtual_device::{BUS_VIRTUAL, OWN_PHYS, VirtualDevice};
pub use virtual_pad::{AxisDef, VirtualPad};

/// The one format version of every file (ADR 0015).
pub const FORMAT_VERSION: u32 = 1;
