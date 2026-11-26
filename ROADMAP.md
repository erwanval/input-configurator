# Input Configurator — Roadmap

> How to work on an item (reading order, safety rules, recording decisions, progress log) is in `AGENTS.md`.
> Each item is meant to be picked up by an agent **with no memory of the design discussions**: everything it needs is in the files listed under "Read first". If something is missing or ambiguous, ask the author instead of guessing.
> Milestones are ordered; each ends with something usable on the reference test machine. No dates (personal project).
> **Status** is the marker at the end of each item's heading: `[todo]`, `[in progress]` or `[done]`. Update it in the same commit as the work.

## T0 — GUI toolkit and packaging spike (before the T ADRs) [todo]
**Read first:** SPEC §2, §6.3, §6.4, §7; `mockups/v3/index.html` (button editor and Profiles tab).
- Build **the same screen twice**, once with **iced** and once with **Slint**: the Devices tab with a device drawing (SVG) and the button editor, styled like mockup v3. Include the hard bits: SVG drawing with clickable buttons and callouts, the red-dot capture field, a drag-to-reorder list, a text filter field, the system folder picker (xdg-desktop-portal), light/dark.
- A **static (musl) hello-world service** started as a systemd user unit.
- The **self-install and update flow** end to end: first run from a downloaded file, menu entry, user unit, then updating to a newer signed build (minisign) and refusing a badly signed one. Decide the download form (single file or archive).
- Test on the author's Nobara and a **Bazzite VM**.
- Report per toolkit: how close it feels to the mockup, code size and effort, binary size, Wayland/KDE behaviour, licence constraints (Slint's attribution).
- **Done when:** the author has tried both builds and chosen a toolkit (recorded as ADR T1), and the install/update flow is shown to work on both systems (feeds ADR T9 and M5).

## T — Technical decisions (before M0) [todo]

Output: one ADR per decision in `docs/adr/`, plus a skeleton where relevant. The recommendations below are starting points; **the author approves each ADR** before M0 starts.

| # | Decision | Recommendation / constraints |
|---|---|---|
| T1 | **GUI toolkit** | Record the result of spike T0 (iced or Slint; pure Rust, no WebKit, SPEC §6.4). Constraints: KDE Wayland first; the tray is **not** in the GUI (SPEC §7.10: the service owns it); reading device input for "press to find" goes through the service, not the GUI. |
| T2 | **Workspace layout** | Suggested crates: `core` (pure engine, no I/O), `service` (daemon), `devices` (vendor modules: Logitech HID++, Razer), `ipc` (shared message types), `gui`. The service binary must not depend on GUI libraries and is built fully static (musl, SPEC §6.3). |
| T3 | **IPC** between GUI and service | Requirements: local only; live event stream for "press to find" and the test view; request/response for config changes. Candidates: Unix socket in `$XDG_RUNTIME_DIR` with JSON or `postcard` messages, or D-Bus (`zbus`, session bus). Must support the GUI (single instance, SPEC §7.12) and the tray. The live key stream gives the keys of grabbed devices too, which no other program can read: check the peer's uid, allow one GUI, and state the accepted risk in the ADR. |
| T4 | **Exact TOML schema** | For devices, presets, profiles, macros, settings and `.icx`, following SPEC §6.5. Include a `version` field and a migration rule. Rewrites must keep hand-written comments and formatting where possible (e.g. `toml_edit`, SPEC §6.5). Write example files for the author's three devices. Files are named by item id, in a folder per kind (per type for presets), so *Reset* keeps a broken file's id and type; runtime state goes to `$XDG_STATE_HOME/input-configurator/state.toml`, not the configuration folder (SPEC §6.5). |
| T5 | **Async model** | `tokio` vs threads + `epoll`. Latency target < 1 ms added (SPEC §6.1). Timers for turbo and macros must not drift: use absolute deadlines. |
| T6 | **KDE integration** | KWin script ↔ service channel for reading the cursor position (spike used the journal; the app should use `callDBus` back to the service; the service loads the script over D-Bus at start and unloads it on exit, SPEC §5.1 Macros), and detection of screen-layout changes for the absolute pointer. |
| T7 | **Device definition files and drawings** | Format of the shipped device definition files and SVGs (inputs, positions, variants, and each input's **standard role** where one exists, for preset conversion, SPEC §5.1 Profiles), the **virtual pad identity** for controllers (name, VID:PID, version, button labels; default Xbox 360, SPEC §5.2 Controllers), how nodes are grouped into one device and the input-id roles of generic devices (USB interface, and other buses; SPEC §4.2, §6.5), and how the GUI renders them. Uses the mockup's drawings as placeholders until M6. |
| T8 | **Logging & diagnostics** | Log location, levels, and a "copy diagnostics" button for friends' bug reports (device list, versions, no keystrokes). |
| T9 | **CI and releases** | GitHub Actions (or local only): build, `clippy`, tests, release artefact (GUI + static service) signed with minisign, published to GitHub Releases for the in-app updater (SPEC §6.3). Keep the private signing key off CI if practical. |

**Done when:** spike T0 is done and ADRs T1–T9 are approved by the author.

---

## M0 — Project skeleton [todo]
**Read first:** SPEC §4.2, §5.1 Safety, §5.2, §6; ADRs 0004, 0006, 0009 and T1–T9; `spikes/README.md`.
- Workspace per T2, CI per T9, `LICENSE` (MIT) already present.
- Device discovery: list physical devices with their type and slot (SPEC §4.2, ADR 0009), their nodes' USB interfaces and capabilities. Slot map kept in `$XDG_RUNTIME_DIR` across service restarts; ties in USB port path broken by `inputN`, after checking that `inputN` follows connection order (SPEC §4.2).
- Safety foundations, in place before any remapping:
  - single-node grabs;
  - release on any exit path;
  - emergency stop (hold Ctrl+Alt+⌫ for 2 s, SPEC §5.1 Safety) with its effects;
  - pause/resume, with the paused state saved across restarts in the state file (SPEC §5.2 Profiles and state, §6.5);
  - full release (SPEC §5.2 Presses, releases and grabs); emergency stop independent of the engine (200 ms cleanup deadline, then exit with an error code and restart paused), systemd watchdog (`WatchdogSec=5s`), `Restart=on-failure` with a start limit that never cuts in before the crash-loop guard, and the crash-loop guard itself (its paused state saved), invalid config never grabs (SPEC §5.2 Emergency stop and failures);
  - never read or grab our own virtual devices;
  - a small CLI (`input-configurator-service pause | resume | status`, over IPC), so pause and resume work before the tray exists (M4, step 6).
- **Done when:** `input-configurator-service --list` prints the author's devices with correct interface roles, the emergency stop and pause have unit tests, and the author has checked the emergency stop on hardware (checklist provided, including what Firefox, Kate and Konsole do with a held Ctrl+Alt+Backspace on a keyboard that isn't grabbed, SPEC §5.2 Emergency stop and failures).

## M1 — Keyboard & mouse remapping (no GUI) [todo]
**Read first:** SPEC §4.2, §5.1 Remapping model, §5.2 (all of it), §6.5; ADRs 0005, 0007, 0009 and T3–T5.
- Hotplug (udev), suspend / resume and session switching treated as reconnects (SPEC §5.2 Profiles and state), per-node grab, one virtual device per grabbed physical device with stable name and ids, a fixed full capability set, kept until disconnect or full release, without joystick, gamepad or tablet codes (check how KDE classifies it, and that udev tags it neither joystick nor tablet), keyboard LED forwarding (SPEC §5.2 Virtual devices).
- Actions: key/shortcut, mouse button, wheel, disabled, default, profile switch (whole profile or device preset: fixed, next / previous, or a cycle list), with the behaviours allowed per action (SPEC §5.2 Behaviours).
- Behaviours: normal, toggle, turbo, toggle-turbo; fixed or random interval (default 100 ms, minimum 40 ms, more for shortcuts), exactly as SPEC §5.2.
- Engine rules (SPEC §5.2 Presses, releases and grabs): release goes to whatever handled the press, reference-counted outputs, grab only nodes with a changed mapping and only once none of their keys is held, kernel key repeat never counts as a press, keys held elsewhere combine with remapped output, hi-res wheel handling (including partial steps), tap and shortcut timings.
- Presets/profiles from TOML; live reload with the hand-edit rules (watch, keep last good version, atomic writes, SPEC §6.5); last active profile restored at start.
- Global buttons per device (priority over the preset, inactive on No preset) and the built-in *No preset (except Global buttons)* (SPEC §5.1 Profiles).
- Profiles as slot entries, a slot with no entry on No preset (SPEC §5.1 Profiles); first-run state: one empty "Default profile" (SPEC §5.2 Profiles and state).
- Notifications for profile / preset switches made from a button (SPEC §5.2 Profiles and state).
- IPC server: device list, live input events ("press to find") and emitted output events (live feedback, SPEC §5.1 Feedback and testing), apply/switch/pause.
- **Done when:** the author's Naga side panel and G910 standard keys are remapped from hand-written TOML (examples from T4), with turbo/toggle working and added latency < 1 ms (the Python spike measured a median of 59 µs). Author checklist provided.

## M2 — Device modules [todo]
**Read first:** SPEC §4.3, §5.2 (Default action, Controllers, Ghost controller, Naga side panels); `spikes/README.md` (G910, Naga, controller sections); spike scripts `probe.py`, `naga_panels.py`, `pad_test.py` as reference implementations.
- **G910:** HID++ G-key unlock in any preset other than No preset, restored on pause/exit/No preset. G1–G9 default to F1–F9; M1–M3 and MR become remappable inputs. Check whether G1–G9 in hardware mode have their own `MSC_SCAN` values, for press to find under No preset (SPEC §5.2 Default action).
- **Naga Trinity:**
  - panel in use: selected in the GUI, updated by swap reports (1 s debounce, `00` ignored) and keys above 7, saved per slot (SPEC §5.2 Naga side panels);
  - per-panel mappings;
  - **DPI over the Razer protocol.** This starts with a ½-day spike, because it hasn't been verified: OpenRazer's driver source documents the protocol; read the DPI before writing it, write it **volatile only** (never to onboard storage), and give the author a checklist. Actions: set stage, next / previous stage, **hold for DPI stage X** (sniper). Stages (1 to 10, one value each, range and step from the device definition) belong to the mouse's slot; each preset may pick a starting stage, default the mouse's own DPI (SPEC §5.1 DPI). DPI notification (SPEC §5.2 Profiles and state). At every start, the G910 back in hardware mode and each mouse's own DPI kept in `$XDG_RUNTIME_DIR` (SPEC §5.2 Emergency stop and failures).
- **Controllers:**
  - several identical pads (co-op), one slot each in connection order, a pad waking from sleep sent back to its slot by its `uniq` kept in memory (SPEC §4.2, ADR 0009); per-slot presets; Identify (rumble) and rename; one pad virtualised ⇒ all pads of that type virtualised (SPEC §5.2 Controllers). Check that the order virtual pads are created in is the order games see, for a game already running and for one started afterwards (ADR 0009).
  - virtual Xbox 360 pad with the standard buttons and ranges (real values scaled, inputs matched by standard role, pads without standard roles never virtualised automatically and shown "not supported yet"): buttons, d-pad, LB/RB, L3/R3, and LT/RT as buttons (press point with hysteresis), all with every behaviour; stick axes passed through; hat directions and triggers combining across sources (SPEC §5.2 Presses, releases and grabs);
  - virtual pads survive the real pad disconnecting (sleep) and profile switches (kept as pass-through), player order = connection order;
  - keyboard or mouse output to "Controller 1", including virtualising an already connected Native pad (SPEC §5.2 Controllers);
  - check the pad over a USB cable (`xpad`): its VID:PID, and whether it sends the same inputs as over the adapter, so its definition can list both as one type (SPEC §4.2);
  - rumble forwarding;
  - check whether the xone adapter re-enumerates on resume from suspend, so pads reconnect (SPEC §5.2 Profiles and state);
  - **controller helper (root), ADR 0001.** Starts with a spike on the xone pad: hide and restore, programs that already had it open drop it, logind doesn't re-grant access on a session change, crash cases (service killed, helper killed, both), reconnect after sleep while hidden, a new pad of a type that has virtual pads created hidden from the start (SPEC §5.2 Ghost controller; the helper's rule file must sort between our `70-` rule and systemd's `73-seat-late.rules`, so it drops `uaccess` after we add it and before it's applied). Then the helper itself, with its strict scope, and un-hiding on a full release and whenever a virtual pad is destroyed (SPEC §5.2 Controllers). Author checklist with Ember Knights.
  - Detect an active `inputplumber.service` (SPEC §6.3).
  - Check Ember Knights with **Steam Input on** while the real pad is hidden. If it works, drop the "Steam Input off" requirement (SPEC §4.3); if not, the controller view says to turn it off.
- **Done when:** the author's three devices are fully covered, each checked by the author.

## M3 — Macros [todo]
**Read first:** SPEC §5.1 Macros, §5.2 Macros; `spikes/README.md` (absolute cursor); ADR T6.
- Macro engine: steps (including controller buttons), delay modes with exact or random delays, play once / loop modes, several macros at once, immediate cancellation that releases everything, pause between loops defaulting to 0 ms, a running macro keeping the version it started with when it's saved (SPEC §5.2 Macros).
- Relative mouse moves (in "units", through the dedicated macro pointer, SPEC §5.2 Virtual devices).
- Absolute positions on KDE: a uinput absolute device sized to the screen layout, recreated when screens change; screen-layout check and stored layout per macro (SPEC §5.2 Macros); cursor read-back via KWin script → D-Bus. Check display scaling other than 100 % (positions in logical pixels, SPEC §5.2 Macros).
- Recording: from the GUI (over IPC, with the "Ignore input while this window has focus" option and the start / Stop trimming rules, SPEC §5.2 Macros), and with the quick-record shortcut or the tray, which work anywhere except while paused (empty by default, the G910's MR suggested; SPEC §5.1 Macros) and save a macro assigned to no button; a device button as the shortcut never causes a grab, and controller buttons can't be one. Recording limits: one at a time, tray recording state, pause / emergency stop end it and keep what was captured, 10-minute auto-stop (SPEC §5.1 Macros).
- **Done when:** the mockup's two sample macros ("Interact + dodge", "Build order") can be recorded, saved, replayed in a game and stopped mid-way without stuck keys. Author checklist provided.

## M4 — GUI (v1 feature-complete) [todo]
**Read first:** SPEC §5 (all), §7; `mockups/v3/index.html` (open in a browser and click through every tab; the URL-hash shortcuts at the end of its script open specific states); ADRs 0009, T1, T3, T7.
Order:
0. **Mockup update (v3 → v4)**, before coding the GUI, for everything the spec added since v3. The author reviews it.
   - **Devices tab:** the device list with slot names, known slots that aren't connected, *Forget this slot* and *Show all devices* (SPEC §4.2); the device status table, including "Waiting for you to release <key>" (SPEC §5.2 Virtual devices); the *Changed buttons* list next to the drawing (SPEC §7.1); the live feedback strip; the Naga panel "In use" marker; DPI stages in device settings (SPEC §5.1 DPI); the helper offer in the controller view; the "seen as an Xbox pad" warning for other pad models (SPEC §5.2 Controllers); the pointer speed hint (SPEC §5.2 Virtual devices); the "Using the last good version" marker and the "Another program is using this device" error (SPEC §5.2); keyboard focus on the drawing for press to find (SPEC §7.2); the app's own virtual devices, and other programs' as read-only, under *Show all devices* (SPEC §4.2); controllers without standard gamepad codes shown "not supported yet" (SPEC §5.2 Controllers); the *Forget this slot* dialog's warning when a kept virtual pad goes (SPEC §4.2); press to find showing "would switch to…" for profile, preset and DPI actions (SPEC §7.2).
   - **Button editor:** behaviours on *Default* (the v3 mockup hides them; SPEC §5.2 Behaviours allows all four); the DPI actions (SPEC §5.1); the profile cycle list; Global buttons (switch, drawing marker, "Not active in" list) and *No preset (except Global buttons)*; the quick-record marker and a mapping shown "replaced by Quick record"; the searchable key list next to the capture field (SPEC §5.2 Keys); the online-games tooltip on *Turbo*, *Toggle-turbo* and *Macro* (SPEC §5.2 Behaviours); the "Controller 1 (<slot>)" label for *Controller* actions on a keyboard or mouse, and "Controller 1 (no controller connected)" (SPEC §5.2 Controllers); the behaviour section hidden when *Default* is "nothing" (SPEC §5.2 Behaviours).
   - **Presets and profiles:** the **Presets tab** with *Convert to…* and its preview, four groups (SPEC §5.1 Profiles, ADR 0009); the optional starting DPI stage per preset ("Mouse's own DPI"); the Profiles tab with slot entries; *Duplicate profile* and unique names; the shared-preset dialog in every context: Devices tab, Presets tab, two slots of one profile, a temporary preset, with "Apply everywhere it's used (N)" (SPEC §5.1 Profiles); the conversion preview for Naga panel variants.
   - **Macros tab:** the visual link between a key's down and up steps; multi-select of steps, with box selection on the timeline, and the "Allow unsafe macro" highlight style (SPEC §5.1 Macros); random delay ranges; relative moves labelled "units"; how a macro shows the screen layout it was recorded on (SPEC §5.2 Macros); the recorder's "Ignore input while this window has focus" checkbox; the macro *Preview* (visual only); the offer to restore an unsaved draft after *Quit* or an update (SPEC §5.1 Macros).
   - **Settings:** the Backups list with Restore (SPEC §5.1 Backups); the notification and update-check settings; "Show a desktop notification when recording starts and stops"; the close setting renamed "Closing the window keeps remapping running in the tray" and no longer greyed out when the tray icon is hidden (SPEC §7.10); the read-only list of Ctrl shortcuts (SPEC §7.2).
   - **Whole app:** multi-select in item lists; the undo / redo history and its toast (SPEC §5.2 Undo and redo); placement of the **Test** view (SPEC §5.1 Feedback and testing); the banner when the service isn't usable (SPEC §7.12); the update dialog's warning; the tray icon states (normal, paused, recording, error).
   - **Remove from v3:** "Start minimized in the tray"; "the next button I press gets this macro" (after v1, SPEC §5.3); the import *Device targets* prompt (ADR 0009).
1. On launch, start the service if it isn't running; single instance; a banner when the service isn't usable (SPEC §7.12). Devices tab: list (with types and slots, not-connected slots, *Forget this slot* and *Show all devices*, SPEC §4.2), drawings with the *Changed buttons* list (SPEC §7.1), press-to-find, button editor (action + behaviour, remembered previous settings, capture field with red-dot listening state and the all-keyboards grab while listening, SPEC §5.2 Keys; Remapped / Native / Paused status per device; live feedback strip "Side 3 → Ctrl+C", SPEC §5.1 Feedback and testing).
2. Presets and profiles: Preset menu, Presets tab with *Convert to…* and its preview (Converted / Not on the new device / New on this device / Reset to Default), read-only No preset and No preset (except Global buttons), Global buttons ("Global button" switch, drawing marker), "no way back" warning, deletion rules (SPEC §5.2 Profiles and state), shared-preset prompt, Profiles tab (filter, A–Z / custom drag order, "+N" lists, *New profile* / *Duplicate profile* with unique names). Undo / redo history kept by the service, one step per user action (SPEC §5.2 Undo and redo).
3. Macros tab: list, inline step editing, multi-select with pair completion and "Allow unsafe macro", Save / Discard / Undo / Redo, the unsaved-draft recovery after *Quit* or an update (SPEC §5.1 Macros), back-to-button flow.
4. Settings: quick-record shortcut and its notification setting, emergency-stop info, notifications for profile switches and DPI changes, "Start remapping when I log in" (enables / disables the user unit), tray icon option, "Closing the window keeps remapping running in the tray" (SPEC §7.10, available even with the tray icon hidden), updates (check / update, "Check for updates when the app starts", SPEC §6.3), backup, the read-only list of Ctrl shortcuts (SPEC §7.2).
5. Export / import dialogs: "Export a backup before import" checkbox, Backups list with Restore in Settings (SPEC §5.1 Import), device settings (name, Global buttons and DPI stages) section, slots and types instead of physical devices (no device targets, SPEC §5.1 Import), keyboard layout check on import (SPEC §5.1 Import), dependency inclusion, folder picker, conflicts (same id or same name, id-preserving Overwrite, redirecting Skip, SPEC §5.1 Import) with per-item and bulk resolution, abort.
6. Tray (implemented in the **service**, SPEC §7.10): profiles (first 7 plus "More…"), pause / resume, record macro, open GUI, quit (stops the service and the GUI, no confirmation, SPEC §7.10); left click opens the menu; icon states and the active profile in the tooltip.
7. Test view (raw and emitted events side by side), placed as designed in step 0.
- Preset conversion test in v1: G910 → the author's Logitech wireless keyboard (`046d:4023`) and Naga → Logitech wireless mouse (`046d:4091`); controller → controller once a second controller model is on hand.
- **Done when:** every interaction in the updated mockup (v4) works against the real service without hand-edited TOML, and the author has walked through it.

## M5 — Packaging, first run, immutable distros [todo]
**Read first:** SPEC §2, §6.3 (Installation); spike T0 results; ADR T9.
- Release download with the GUI + static service binaries (form chosen in T0).
- First-run setup:
  - copy both binaries to `~/.local/share/input-configurator/bin/`, write the menu entry, install and enable the systemd **user** unit;
  - check device access, and only if needed install the udev rule via `pkexec`.
- One-click signed in-app update (GitHub Releases, minisign), cancelled as a whole if the root prompt is declined (SPEC §6.3), GUI/service version check, backup before a file-format migration (SPEC §5.1 Backups); uninstall action.
- Test matrix (VMs plus the reference test machine): Nobara/Fedora and **Bazzite** (immutable, InputPlumber present). SteamOS if a device is available. Check SELinux, `/etc/udev/rules.d` persistence across an OS update, an update from the previous release, the documented rollback (SPEC §6.3), and that the service keeps applying the last profile in Bazzite Game Mode (SPEC §3), including that Game Mode's session reaches `graphical-session.target`, which starts the user unit (SPEC §6.3).
- Install the controller helper at first run, in the same `pkexec` prompt as the udev rule when that is needed; declining keeps the offer in the controller view (SPEC §6.3); root-owned binary in `/usr/local/libexec/`, socket-activated system unit; helper update and removal.
- README for friends: install, why root is needed and exactly what the helper does (ADR 0001), Steam Input note (as settled in M2), Game Mode note (SPEC §3), what the emergency stop does on keyboards that aren't remapped (SPEC §5.2 Emergency stop and failures), rollback, uninstall.
- **Done when:** a friend installs and uses it without help on one of the tested distros.

## M6 — Visual design pass [todo]
**Read first:** SPEC §7; `mockups/v3/`.
- Icons, colours, typography, light/dark following the KDE theme.
- Proper device line drawings: Naga top, 12- and 7-button panels (7-button layout clockwise from the left: 1, 2, 3, 7, 6, 5, 4; centre is not a button), G910 with layout-aware labels, Xbox pad, 8BitDo Ultimate 2 with its back paddles and Steam Controller with its back buttons (when those devices are added), generic devices.
- Postponed on purpose until the UI structure is stable.

---

## After v1 (backlog, not ordered)
- Per-application automatic profiles (KDE first).
- Tap-vs-hold, double-tap, layers / shift button.
- Controller: stick movement remapping, deadzones, sensitivity; keys mapped to stick movement.
- Controller: a target picker for *Controller* actions on a keyboard or mouse, e.g. a second player on keyboard (SPEC §5.2 Controllers).
- Sony pads and handheld PCs' built-in controllers (Steam Deck, ROG Ally…): dedicated support. First a virtual pad that copies the real model, then full UHID emulation (SPEC §5.3).
- Razer protocol work (capture Synapse in a Windows VM): Naga onboard memory, 2-button panel buttons, querying the attached panel at startup.
- 8BitDo Ultimate 2, **Steam Controller (newer model)** and other devices: a hardware spike as soon as each one is on hand (8BitDo: what the back paddles emit in each connection mode, XInput dongle / D-Input / Bluetooth / wired; Steam Controller: hidraw and the root helper, trackpads/gyro, back buttons, kernel driver; SPEC §4.3). Then test preset conversion from the Xbox pad to it.
- Absolute mouse positions on GNOME / wlroots.
- Racing wheels, flight sticks and other controllers without standard gamepad codes (SPEC §5.3).
- Horizontal scrolling and wheel tilt, as inputs and as *Wheel* actions.
- Quick record and assign: the next button pressed gets the new macro.
- G910 M1–M3 LEDs showing the active preset.
- A *Pause / resume remapping* action on a button (SPEC §5.3).
- Manual player order for controllers, recreating the virtual pads in the chosen order (SPEC §5.3).
- Copy the real device's KDE pointer settings to its virtual device automatically (SPEC §5.2 Virtual devices).
- Text macros.
- UI translations (the UI is English-only in v1).

## Risks to watch
- **Pure-Rust GUI toolkit maturity** (iced or Slint): text input, folder picker, drag-and-drop, SVG. Spike T0 tests these first.
- **Controller helper restore:** a bug that leaves a pad hidden means no controller until replug or reboot. Restore on connection loss and on helper start are mandatory and tested (M2).
- **Signing key**: losing the minisign private key breaks the update chain; keep a backup.
- **InputPlumber on Bazzite** grabbing controllers first (SPEC §6.3).
- **xone driver updates** changing names or IDs: match devices by VID:PID + capabilities, never by name.
- **Anti-cheat** in online games may flag turbo or macros. Document it; it doesn't change the design.
