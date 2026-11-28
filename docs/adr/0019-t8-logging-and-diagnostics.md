# ADR 0019: T8 — the service logs to the journal, the GUI to a small file; input events can't be logged; diagnostics are a redacted text report

- **Status:** Accepted (2026-11-28).
- **Related:** `SPEC.md` §5.1 Feedback and testing, §6.3, §7.12; `AGENTS.md` (Privacy); `ROADMAP.md` T8, M0, M4; ADRs 0009, 0014 (T3), 0016 (T5).

## Context

- Friends will report bugs from their own machines, so a report must be easy to produce and safe to send: device list and versions, **no keystrokes** (ROADMAP T8), and no serials (ADR 0009).
- The live feedback and Test view streams carry keystrokes and are never written to a log (`SPEC.md` §5.1). The service reads every keyboard all the time (the emergency stop), so a single debug line printing events would turn the log into a keylogger.
- The service runs as a systemd user unit (`SPEC.md` §6.3), so its standard error already goes to the journal. The GUI is started from the menu, from the tray (`systemd-run --user`, `SPEC.md` §7.10) or from a download; where its standard error ends up depends on how it was started.
- The diagnostics are needed most when the service doesn't run (the GUI's banner, `SPEC.md` §7.12), so the GUI must be able to collect them alone.

## Decision

### Logging
- **Library:** `tracing` in every binary, with levels `error`, `warn`, `info` (default), `debug`, `trace`.
- **Service:** writes to standard error with the `<N>` priority prefix systemd understands, so the journal keeps each line's level. Read with `journalctl --user -u input-configurator.service`.
- **GUI:** writes to `$XDG_STATE_HOME/input-configurator/gui.log` (the previous run's file kept as `gui.log.1`, each capped at 1 MB) and to standard error.
- **Helper:** writes to standard error, which its system unit sends to the system journal. It logs requests by type and sysfs path, never anything about input.
- **Level:** `IC_LOG=<level>` (a `tracing` filter) at start. *Verbose logging* in the diagnostics view switches the service and the GUI to `debug` until they restart, through IPC (ADR 0014); it's never saved.

### Input events can't reach a log
- The types that carry input (evdev events, HID reports, engine inputs and outputs, IPC stream events) implement `Debug` and `Display` as `<input event>`, with no code or value. Logging one by mistake prints nothing useful.
- Their real contents can be printed only in builds with the `trace-input` Cargo feature, which exists for local debugging in the test VMs, is never enabled in releases, and is checked by the release job like the other test features (ADR 0020).
- What may be logged about input: device and node names, roles, counts, timings, and the fact that a stream started or stopped. Never codes, values or key names.
- The IPC server logs requests by type only, never their streams.

### Diagnostics (*Copy diagnostics*, *Save to file…*)
- **Where:** Settings (About) and the banner's *Show details* (`SPEC.md` §7.12). The report is shown in a read-only text box before it's copied or saved, so the user sees exactly what is sent.
- **Who collects:** the GUI, always. It asks the service for its part over IPC when the service answers, and says "service not reachable" otherwise.
- **Contents** (plain text, sections in this order):
  1. versions: app, IPC, helper protocol and build hash, whether the installed helper matches; build features of the service (`--version`, ADR 0012);
  2. system: distro and version (`/etc/os-release`), kernel, desktop and session type, KWin version, whether InputPlumber is active, SELinux mode;
  3. install: install folder layout and `current` target (paths with `$HOME` shown as `~`), the udev rule and the helper (installed or not, checksum match), unit state (`systemctl --user is-enabled` and `is-active`), *Start remapping when I log in*;
  4. service state: paused, crash-loop guard entries, the KWin bridge (ADR 0017), the helper connection;
  5. devices: for each listed device its type id, name, VID:PID, bus, USB port path (it identifies a socket, not a unit or a person, and helps with slot order), kind, slot, status (`SPEC.md` §5.2 Virtual devices), driver, and each node's role, capabilities summary and access (readable, grabbed); virtual devices of other programs as a list of names;
  6. configuration: counts of profiles, presets, macros and device settings, the list of broken or unreadable files with their error messages and paths relative to the configuration folder, the settings file's values;
  7. logs: the last 300 lines of the service's journal for the current boot, and the last 300 lines of `gui.log`.
- **Never included:** serials (`uniq`), Bluetooth addresses, the user's name or home path, profile, preset and macro names, macro contents, the IPC streams.
- **Redaction** is done by the code that builds each section (only allowed fields are written), and a final pass replaces the home path, the user name and anything shaped like a MAC address or a serial seen in the device list, as a safety net.

## Rejected options

| Option | Why not |
|---|---|
| **Service log files** in `$XDG_STATE_HOME` | The journal already rotates, keeps levels and timestamps, and survives crashes; files would need our own rotation. |
| **The GUI's log in the journal only** | Its standard error goes to different places depending on how it was started (menu, tray unit, download, terminal); a file is always in the same place. |
| **A rule "don't log events"** without type support | One forgotten `debug!("{event:?}")` is enough to log keystrokes; making the types unprintable removes the mistake. |
| **Anonymised but automatic upload** | No servers or telemetry (`SPEC.md` §2, §5.4). The user copies the report into a message. |
| **Including profile and preset names** | They're the user's own words and aren't needed to debug devices; counts and file errors are. |

## Consequences

- Every new input-carrying type must use the redacting `Debug` implementation; a test checks the known types print `<input event>`.
- Bug reports from friends are one paste: versions, devices, access, file errors and recent logs.
- The report format is plain text, so it can grow without a version; it's for people, not tools.

## Amendments

### 2026-11-28
From building the service's logging (ROADMAP M0, step 5):
- **The `<N>` prefix only when standard error is the journal stream:** systemd sets `JOURNAL_STREAM=<device>:<inode>` for it, but child processes inherit the variable (Plasma passes it to every app it starts, terminals included). The service compares it with standard error's own device and inode, as systemd documents, and writes plain lines otherwise.
- **A failed write is dropped:** `tracing-subscriber` reports a failed write with `eprintln!` on the same standard error, which panics when that stream is broken, and `panic = "abort"` makes the panic a crash (seen with the service's output piped into `head`). Its internal error reports are off. Only lines written while standard error is broken are lost, and they couldn't be written anyway. journald keeps services' streams in its file descriptor store across its own restarts (systemd 259), so only a reader that goes away (a closed pipe or terminal) breaks the stream.
