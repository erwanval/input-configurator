//! D-Bus on the control thread (ADR 0016): desktop notifications on the session bus, and logind
//! on the system bus (the graphical session, suspend, session switches). zbus runs its own
//! small executor thread for the connections; everything here is awaited on the control thread.

use std::collections::HashMap;
use std::os::fd::OwnedFd;

use zbus::proxy::{PropertyStream, SignalStream};
use zbus::zvariant::{OwnedObjectPath, Value};
use zbus::{Connection, Proxy};

const APP: &str = "Input Configurator";
const LOGIN1: &str = "org.freedesktop.login1";

/// What a notification is about. A new notification of a kind replaces the previous one
/// instead of stacking (`SPEC.md` §5.2 Profiles and state), while that one is still open: Plasma
/// shows nothing for a notification that replaces one already closed (checked in the Nobara
/// VM, 2026-12-09), so a closed one is forgotten ([`Notifier::closed`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Note {
    /// The emergency stop, starting paused, the crash-loop guard.
    Paused,
    /// A profile or device preset switched from a button.
    Switch,
    /// Configuration files that can't be used.
    Files,
    /// A DPI change from a button.
    Dpi,
    /// A macro that can't run (`SPEC.md` §5.2 Macros).
    Macro,
    /// A recording started or stopped (`SPEC.md` §5.1 Macros).
    Recording,
    /// A pad that isn't Xbox-type got a virtual pad (`SPEC.md` §5.2 Controllers).
    Pad,
}

/// Desktop notifications (`org.freedesktop.Notifications`).
#[derive(Debug)]
pub struct Notifier {
    conn: Option<Connection>,
    ids: HashMap<Note, u32>,
}

impl Notifier {
    pub async fn connect() -> Notifier {
        let conn = match Connection::session().await {
            Ok(c) => Some(c),
            Err(e) => {
                tracing::warn!("no desktop notifications: no session bus ({e})");
                None
            }
        };
        Notifier {
            conn,
            ids: HashMap::new(),
        }
    }

    /// The server's `NotificationClosed` signal (expired, dismissed or replaced): the ids it
    /// closes.
    pub async fn closed_stream(&self) -> Option<SignalStream<'static>> {
        let conn = self.conn.as_ref()?;
        let proxy = Proxy::new(
            conn,
            "org.freedesktop.Notifications",
            "/org/freedesktop/Notifications",
            "org.freedesktop.Notifications",
        )
        .await
        .ok()?;
        proxy.receive_signal("NotificationClosed").await.ok()
    }

    /// A notification was closed: the next one of its kind is a new one.
    pub fn closed(&mut self, id: u32) {
        self.ids.retain(|_, v| *v != id);
    }

    pub async fn send(&mut self, kind: Note, summary: &str, body: &str) {
        let Some(conn) = &self.conn else { return };
        let replaces = self.ids.get(&kind).copied().unwrap_or(0);
        let hints: HashMap<&str, Value<'_>> = HashMap::new();
        let reply = conn
            .call_method(
                Some("org.freedesktop.Notifications"),
                "/org/freedesktop/Notifications",
                Some("org.freedesktop.Notifications"),
                "Notify",
                // Until the app has its own icon (ROADMAP M5), a standard one.
                &(
                    APP,
                    replaces,
                    "input-keyboard",
                    summary,
                    body,
                    Vec::<&str>::new(),
                    hints,
                    -1i32,
                ),
            )
            .await;
        match reply.and_then(|m| m.body().deserialize::<u32>()) {
            Ok(id) => {
                self.ids.insert(kind, id);
            }
            Err(e) => tracing::warn!("notification not shown: {e}"),
        }
    }
}

/// logind: the user's graphical session, its `Active` property, and suspend.
#[derive(Debug, Clone)]
pub struct Logind {
    manager: Proxy<'static>,
    session: Proxy<'static>,
    pub session_id: String,
}

impl Logind {
    /// The user's display session (a user service has no session of its own).
    pub async fn connect() -> Result<Logind, String> {
        let e = |e: zbus::Error| e.to_string();
        let conn = Connection::system().await.map_err(e)?;
        let manager = Proxy::new(
            &conn,
            LOGIN1,
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
        )
        .await
        .map_err(e)?;
        let uid = rustix::process::getuid().as_raw();
        let user: OwnedObjectPath = manager.call("GetUser", &(uid,)).await.map_err(e)?;
        let user = Proxy::new(&conn, LOGIN1, user, "org.freedesktop.login1.User")
            .await
            .map_err(e)?;
        let (mut id, mut path): (String, OwnedObjectPath) =
            user.get_property("Display").await.map_err(e)?;
        if id.is_empty() {
            // No display session recorded: the first of the user's sessions.
            let sessions: Vec<(String, OwnedObjectPath)> =
                user.get_property("Sessions").await.map_err(e)?;
            (id, path) = sessions
                .into_iter()
                .next()
                .ok_or("the user has no logind session")?;
        }
        let session = Proxy::new(&conn, LOGIN1, path, "org.freedesktop.login1.Session")
            .await
            .map_err(e)?;
        Ok(Logind {
            manager,
            session,
            session_id: id,
        })
    }

    pub async fn active(&self) -> bool {
        self.session.get_property("Active").await.unwrap_or(true)
    }

    /// The session's `Active` property: its current value, then each change.
    pub async fn active_changes(&self) -> PropertyStream<'static, bool> {
        self.session.receive_property_changed("Active").await
    }

    /// `PrepareForSleep(bool)`: true before suspend, false after resume.
    pub async fn sleep_signals(&self) -> Result<SignalStream<'static>, String> {
        self.manager
            .receive_signal("PrepareForSleep")
            .await
            .map_err(|e| e.to_string())
    }

    /// A delay lock: suspend waits (up to logind's limit) until it's closed, so held keys are
    /// released first (`SPEC.md` §5.2 Profiles and state).
    pub async fn inhibit_sleep(&self) -> Result<OwnedFd, String> {
        let fd: zbus::zvariant::OwnedFd = self
            .manager
            .call(
                "Inhibit",
                &("sleep", APP, "Releases held keys before suspend", "delay"),
            )
            .await
            .map_err(|e| e.to_string())?;
        Ok(fd.into())
    }
}

/// Whether `inputplumber.service` is active (systemd over D-Bus): it may grab controllers, and
/// two programs remapping one controller fight over it (`SPEC.md` §6.3 Coexistence). The service
/// never fights for the device; it tells the user.
pub async fn inputplumber_active() -> bool {
    let Ok(conn) = Connection::system().await else {
        return false;
    };
    let Ok(manager) = Proxy::new(
        &conn,
        "org.freedesktop.systemd1",
        "/org/freedesktop/systemd1",
        "org.freedesktop.systemd1.Manager",
    )
    .await
    else {
        return false;
    };
    // An error here is "no such unit": not installed, or not loaded.
    let Ok(unit): Result<OwnedObjectPath, _> =
        manager.call("GetUnit", &("inputplumber.service",)).await
    else {
        return false;
    };
    let Ok(unit) = Proxy::new(
        &conn,
        "org.freedesktop.systemd1",
        unit,
        "org.freedesktop.systemd1.Unit",
    )
    .await
    else {
        return false;
    };
    unit.get_property::<String>("ActiveState")
        .await
        .is_ok_and(|s| s == "active")
}
