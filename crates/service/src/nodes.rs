//! Opening a device's nodes for the reader and the engine thread (ADR 0016).

use std::fs::File;
use std::path::Path;
use std::sync::Arc;

use ic_core::emergency::{KEY_BACKSPACE, KEY_LEFTALT, KEY_LEFTCTRL, KEY_RIGHTALT, KEY_RIGHTCTRL};
use ic_core::engine::{DeviceId, NodeId};

use crate::devices::{NodeKind, RawNode};
use crate::engine_thread::Command;
use crate::{evdev, reader};

/// A node the reader must read for the emergency stop: an event node with Ctrl, Alt or
/// Backspace, whatever device it's on (`SPEC.md` §5.1 Safety).
pub fn is_keyboard(raw: &RawNode) -> bool {
    raw.kind == NodeKind::Event
        && [
            KEY_LEFTCTRL,
            KEY_RIGHTCTRL,
            KEY_LEFTALT,
            KEY_RIGHTALT,
            KEY_BACKSPACE,
        ]
        .iter()
        .any(|k| raw.keys.has(*k))
}

/// Opens a node once and hands the same open file to the reader (which reads it) and the
/// engine thread (which may grab it), and returns it. A keyboard node is read all the time (the
/// emergency stop); another only while the engine thread holds its grab.
///
/// `hidden`: the node the controller helper handed over, for a pad hidden from the start: no
/// program saw its state, so its grab doesn't wait for its buttons (`SPEC.md` §5.2 Presses,
/// releases and grabs).
pub fn attach(
    raw: &RawNode,
    hidden: Option<File>,
    id: NodeId,
    device: DeviceId,
    reader: &reader::Handle,
    engine: &crossbeam_channel::Sender<Command>,
) -> std::io::Result<Arc<File>> {
    let fresh = hidden.is_some();
    let file = Arc::new(match hidden {
        Some(f) => evdev::prepare(f),
        None => evdev::open(Path::new(&raw.devnode))?,
    });
    let grabbed = Arc::default();
    let always = is_keyboard(raw);
    let _ = engine.try_send(Command::Node {
        id,
        device,
        file: file.clone(),
        grabbed: Arc::clone(&grabbed),
        always,
        fresh,
    });
    reader.send(reader::Command::Add(reader::Node {
        id,
        device,
        file: file.clone(),
        grabbed,
        always,
    }));
    Ok(file)
}
