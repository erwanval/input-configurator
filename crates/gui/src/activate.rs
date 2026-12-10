//! Bringing the open window to the front on Wayland (the tray's *Open*, SPEC §7.10). A Wayland
//! window can't raise itself: it hands the compositor an activation token (xdg-activation-v1),
//! here the one the desktop gave with the tray click, and the compositor raises it, minimized or
//! behind others. Done on the window's own surface, so it keeps its size and place; making the
//! window again with the token raised it too, but as a new window, placed and sized anew.
//!
//! winit doesn't offer it for an existing window, so this binds xdg-activation-v1 on winit's own
//! Wayland connection, through the window's raw handles.

use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry, wl_surface::WlSurface};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::{self, XdgActivationV1};

/// Hands `token` to the compositor for `window`. `Err`: not on Wayland, or the compositor has no
/// xdg-activation; the caller falls back to making the window again.
pub fn activate(window: &slint::Window, token: &str) -> Result<(), String> {
    let handle = window.window_handle();
    let display = match handle.display_handle().map_err(|e| e.to_string())?.as_raw() {
        RawDisplayHandle::Wayland(d) => d.display,
        _ => return Err("not a Wayland window".into()),
    };
    let surface = match handle.window_handle().map_err(|e| e.to_string())?.as_raw() {
        RawWindowHandle::Wayland(w) => w.surface,
        _ => return Err("not a Wayland window".into()),
    };
    // SAFETY: both pointers come from the live window's handles, on the thread that owns the
    // connection; a connection made from a foreign display doesn't close it when dropped.
    let conn =
        Connection::from_backend(unsafe { Backend::from_foreign_display(display.as_ptr().cast()) });
    let surface_id = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.as_ptr().cast()) }
        .map_err(|e| format!("the window's surface: {e}"))?;
    let surface =
        WlSurface::from_id(&conn, surface_id).map_err(|e| format!("the window's surface: {e}"))?;
    let (globals, mut queue) = registry_queue_init::<Activation>(&conn)
        .map_err(|e| format!("the Wayland globals: {e}"))?;
    let activation: XdgActivationV1 = globals
        .bind(&queue.handle(), 1..=1, ())
        .map_err(|e| format!("xdg-activation-v1: {e}"))?;
    activation.activate(token.to_owned(), &surface);
    activation.destroy();
    queue
        .roundtrip(&mut Activation)
        .map_err(|e| format!("the Wayland connection: {e}"))?;
    Ok(())
}

/// The state of the short-lived event queue: nothing comes back that matters here.
struct Activation;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Activation {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<XdgActivationV1, ()> for Activation {
    fn event(
        _: &mut Self,
        _: &XdgActivationV1,
        _: xdg_activation_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
