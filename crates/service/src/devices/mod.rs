//! Device discovery: udev nodes grouped into devices with a type, roles and a slot
//! (`SPEC.md` §4.2, ADR 0009, ADR 0018).

mod group;
pub mod hidpp;
pub mod razer;
mod scan;

use std::collections::BTreeSet;

use ic_codes::Bits;
use ic_definitions::Capability;

pub use group::{Device, Node, Origin, Serial, group};
pub use scan::scan;

#[cfg(test)]
pub(crate) use group::tests::reference_machine;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum NodeKind {
    #[default]
    Event,
    Hidraw,
}

/// One sysfs ancestor of a node, parent first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ancestor {
    pub syspath: String,
    pub subsystem: String,
    pub devtype: String,
    pub sysname: String,
    /// `bInterfaceNumber`, for a `usb_interface`.
    pub interface_number: Option<u8>,
}

/// An event or hidraw node as udev and sysfs describe it. Plain values, so grouping is testable
/// without devices.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawNode {
    pub kind: NodeKind,
    pub devnode: String,
    pub syspath: String,
    /// The `N` of the parent `inputN` (event nodes only).
    pub input_number: Option<u32>,
    pub name: String,
    pub phys: String,
    /// sysfs `uniq`. Never printed or stored in the configuration (ADR 0009).
    pub uniq: String,
    pub bus: u16,
    pub vid: u16,
    pub pid: u16,
    pub capabilities: BTreeSet<Capability>,
    pub keys: Bits,
    pub rel: Bits,
    pub abs: Bits,
    pub ancestors: Vec<Ancestor>,
}
