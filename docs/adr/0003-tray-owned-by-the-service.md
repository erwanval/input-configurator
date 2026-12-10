# ADR 0003: The tray icon is owned by the service

- **Status:** Accepted (2026-11-21).
- **Related:** `SPEC.md` §6.1, §7.10, §5.2 (paused state); `ROADMAP.md` T1, M4.6; ADR 0002.

## Context

The tray is where the user:
- pauses and resumes remapping;
- switches profile;
- **resumes after an emergency stop**;
- checks the current status. The paused state is saved across restarts, and the author wants the tray to be the natural place to see it.

If the GUI owned the tray:
- either the GUI stays resident all day ("minimize to tray"), a heavy process for a small icon;
- or there is no tray while the GUI is closed, so pausing, resuming and profile switching would all need the app to be opened first.

On Linux, a tray icon is a StatusNotifierItem published over the **D-Bus session bus**. It needs no GUI library.

## Decision

- **The service publishes the tray icon** (StatusNotifierItem over D-Bus, e.g. the `ksni` crate) and sends desktop notifications (`org.freedesktop.Notifications`) itself.
- **Tray menu:**
  - profiles (the first 7, plus "More profiles…");
  - pause / resume;
  - record macro;
  - open the GUI (through the installed menu entry, ADR 0002);
  - quit.
- **The icon shows the paused state clearly.** An option hides the icon.
- **Closing the GUI window quits the GUI;** remapping keeps running. There is no "minimize to tray" or "start minimized" any more.

## Rejected options

| Option | Why not |
|---|---|
| **The tray in the GUI** | The GUI would have to stay resident, or the tray would disappear when the GUI closes, including when it's needed to resume after an emergency stop. |
| **A separate tiny tray program** | One more binary to install, start and update, with no benefit over the service, which is always running anyway. |

## Consequences

- The service gains a D-Bus dependency. It stays free of GUI libraries and builds as a static binary (ADR 0002).
- Tray support is no longer a criterion for choosing the GUI toolkit (roadmap T1).
- Desktops without StatusNotifierItem support show no icon. KDE Plasma supports it; GNOME needs the AppIndicator extension. Remapping, pause and the emergency stop work regardless.
- **The tray's *Quit* stops the service and the GUI** (if open), with no confirmation. It's a clean exit: everything is released and devices are restored, and the crash-loop guard doesn't count it (ADR 0004). The service starts again at the next login only if "Start remapping when I log in" is enabled, and whenever the GUI is opened: **opening the GUI starts the service if it isn't running**.

## Amendments

### 2026-11-22
- **Closing the GUI window** now follows a setting, "Closing the window keeps remapping running in the tray" (default on). Checked: as decided above, the GUI quits and the service keeps running, with its tray, until the tray's *Quit*. Unchecked: closing the window also stops the service, as *Quit* does, so remapping stops and the tray icon disappears. The tray stays owned by the service in both cases; the GUI never stays resident. "Start minimized" stays dropped. The setting applies whether the tray icon is shown or hidden (`SPEC.md` §7.10).

### 2026-11-27
- **Opening the GUI:** the tray's *Open* launches the GUI in a systemd unit of its own (`systemd-run --user`), never as a child of the service: a child would live in the service's cgroup, so a service restart, an update or a watchdog kill would take the GUI with it (`SPEC.md` §7.10).
- **Build:** the service still has no GUI libraries, but it now links glibc and the system `libudev.so.1` instead of being a static binary (ADR 0010).

### 2026-12-08
From ROADMAP M4 step 6 (`SPEC.md` §7.10):
- **`ksni`** publishes the icon and its menu, with its `async-io` feature: the same zbus as the service's other D-Bus code, on a small executor thread of its own. What the user picks comes back to the control thread on a channel; the tray changes nothing by itself. It is started even when no desktop tray is there yet, and registers when one appears. Its licence (the Unlicense) is allowed for this crate only (`deny.toml`).
- **The icons are pixmaps the service draws** (the mockup v4 glyph and a badge per state, at several sizes), not icon-theme names: they need no installed file and look the same on every desktop. Placeholders until the visual design pass (ROADMAP M6).
- **Starting paused is notified** only when the icon is hidden or no desktop tray has taken it 10 s after start.
