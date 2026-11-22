# Remapping engine comparison (Linux)

Status: research input for the spec. No decision made here.
Researched: 2026-11-20, from each project's repository (README, docs, source at HEAD, git history), GitHub/crates.io APIs, and the issue trackers. Anything not confirmed from a primary source is marked **unverified**.

Legend: ✅ supported · ⚠️ partial / workaround / unreleased · ❌ not supported · ? unverified

Dropped: **evremap** (wez). No commit since 2024-06-17, no tagged releases, keyboard-only, one device per process. Not dead, but dormant and a strict subset of the others.

Added for reference only (not evaluated in depth): Handheld Daemon (`hhd-dev/hhd`, Python, LGPL-2.1, handheld-focused, Bazzite's predecessor to InputPlumber), sc-controller (`C0rn3j/sc-controller`, Python, GPL-2.0, controller mapper with GUI), kmonad (Haskell, MIT, keyboard), keymapper (C++, GPL-3.0, keyboard), AntiMicroX (C++, GPL-3.0, gamepad to kb/mouse only). None is a Rust library, and none changes the conclusions below.

---

## 1. Summary table

| Requirement | kanata | xremap | makima | InputPlumber | evsieve | keyd | input-remapper (ref) | **Custom** (`evdev` crate) |
|---|---|---|---|---|---|---|---|---|
| **1a** Per-device grab (EVIOCGRAB) | ✅ | ✅ | ✅ | ✅ (+ hiding) | ✅ | ✅ | ✅ | ✅ easy |
| **1b** Match by VID/PID / name (one node of a multi-node device) | ⚠️ grab by path or exact name; VID/PID only in `definputdevices` for per-device conditions | ✅ `ids:VID:PID`, name substring, path | ⚠️ exact evdev name (config file name) | ✅ udev/evdev/hidraw matchers (VID, PID, name, phys, driver, interface…) | ⚠️ path only (`/dev/input/by-id/…`) | ✅ `[ids]` `VID:PID` with `k:`/`m:` prefixes | ✅ groups nodes by bus+VID+PID+phys | ✅ you choose |
| **2a** Keyboard input | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| **2b** Mouse input (buttons, wheel, motion) | ✅ buttons/wheel; motion only as a trigger | ✅ with `--mouse` | ✅ | ⚠️ no dedicated mouse source driver (generic evdev path) | ✅ | ⚠️ "experimental" | ✅ | ✅ |
| **2c** Gamepad input (Xbox One, 8BitDo U2) | ⚠️ prerelease v1.13 only, not grabbed | ❌ | ✅ (Xbox One tested) | ✅ shipped configs for Xbox One USB/BT and 8BitDo Ultimate 2 | ✅ raw evdev | ❌ | ✅ | ✅ (per-controller quirks are on you) |
| **3a** Key + mouse button output | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| **3b** Mouse movement / wheel output | ✅ | ❌ (scroll "cannot be emitted") | ✅ | ✅ | ✅ | ⚠️ wheel only | ✅ | ✅ |
| **3c** Virtual gamepad output (Xbox-like) | ❌ (docs: controller controls "cannot be used as output") | ❌ | ❌ | ✅ Xbox 360/One/Series/Elite (uinput, Microsoft VID/PID), DualSense, Steam Deck & 8BitDo U2 (UHID) | ⚠️ build one by hand (`device-id=`, `bus=`, `--capability`) | ❌ | ⚠️ generic "gamepad" uinput, no Xbox VID/PID | ✅ medium effort |
| **3d** Hide the physical controller from hidraw/SDL/Steam | ❌ | ❌ | ❌ | ✅ udev rules + `chmod 000` + node re-create (optionally move node) | ❌ | ❌ | ❌ | ⚠️ doable, needs root (copy the approach, not the GPL code) |
| **4a** Toggle (latch hold) | ✅ via virtual keys `toggle` | ❌ | ❌ | ❌ | ? (`--hook … toggle` switches routing, not a latch) | ? | ⚠️ via macros/variables | ✅ |
| **4b** Turbo while held | ✅ `macro-repeat` | ❌ | ❌ | ❌ | ⚠️ `--oscillate`, master only (unreleased) | ✅ `macro_repeat_timeout` | ✅ `repeat`/`hold` macros | ✅ |
| **4c** Toggle-turbo | ? composable (vkey toggle + `macro-repeat`), untested | ❌ | ❌ | ❌ | ? | ? | ✅ `toggle(macro)` | ✅ |
| **4d** Tap-hold, double-tap, layers | ✅ best in class | ✅ multipurpose, double-tap, modes | ⚠️ layouts, custom modifiers | ❌ | ⚠️ hooks/withhold | ✅ | ✅ `if_tap`, `mod_tap`… | ⚠️ large effort for tap-hold done well |
| **5a** Macros with delays (keys, buttons, rel. mouse) | ✅ `macro` with ms delays | ⚠️ sequences + `sleep` (blocks all processing) | ⚠️ sequences, no delays documented | ❌ (external client over DBus) | ⚠️ hooks + `--delay`; author says "not a tool for macros" | ✅ `macro()` with `Nms` tokens (< 1024 ms each) | ✅ `wait`, `mouse_xy`, `wheel` | ✅ |
| **5b** Recorded macros | ✅ `dynamic-macro` | ❌ | ❌ | ❌ | ❌ | ❌ | ❌ | ⚠️ your recorder |
| **5c** Absolute pointer (KDE Wayland) | ❌ (`setmouse` "not supported on Linux") | ❌ | ❌ (tablet passthrough only) | ? (touchscreen target exists) | ⚠️ `--rel-to-abs` (master) | ❌ (abs passthrough only) | ❌ | ? needs a prototype (see §4) |
| **6a** Usable as a Rust library | ⚠️ `kanata` crate exposes `kanata_state_machine`, no documented stable API; LGPL | ⚠️ `Plugin` trait, key events only, "experimental" | ❌ binary | ⚠️ `lib.rs` exists, not on crates.io, GPL-3 | ❌ binary | ❌ C | ❌ Python | ✅ it *is* the library |
| **6b** Live reload / IPC | ✅ live reload + TCP (change layer, fake keys, reload) | ⚠️ `--watch=config`; no control IPC | ❌ restart | ✅ DBus (`LoadProfileFromYaml`, `SetTargetDevices`, intercept mode), polkit | ⚠️ `--control-fifo`, only `toggle` command | ✅ socket: `keyd reload/bind/do` | ✅ DBus daemon | ✅ your design |
| **6c** GUI: list devices + "press a button to identify" | ⚠️ `kanata --list`; TCP output events opt-in, outputs not raw inputs | ⚠️ `--list-devices` CLI | ❌ | ⚠️ DBus device objects; intercept mode / DBus target route events to a client | ❌ (`--print` for debug) | ⚠️ `keyd monitor` CLI | ✅ (its GUI does exactly this) | ✅ |
| **7a** Works on KDE Wayland | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ (evdev/uinput is compositor-agnostic) |
| **7b** Per-app profiles on KDE | ⚠️ community tools (kwanata, kanata-switcher) via TCP | ✅ built-in KWin client | ✅ via `kdotool` (author warns of perf issues) | ❌ (external client loads profiles) | ❌ | ✅ `keyd-application-mapper` (KWin script) | ? | ⚠️ KWin script over DBus (pattern in xremap/keyd) |
| **8** Latency / footprint documented | ? | ? | ? | ⚠️ latency metrics in debug builds, no published numbers | ? | ? (claims "performance and simplicity") | ? | measure yourself |
| **9a** License | LGPL-3.0-only | MIT | GPL-3.0 | GPL-3.0-or-later | GPL-2.0-or-later | MIT | GPL-3.0 | yours (`evdev` = Apache-2.0 OR MIT) |
| **9b** Activity (12 months to 2026-11-20) | very high: 216 commits, v1.12.0 2026-07, v1.13 prerelease 2026-10, ~8.1k★ | high: 201 commits, v0.15.18 2026-11-09, ~2.2k★ | low: 2 commits, v0.10.3 2026-01-31, ~250★, 1 maintainer | very high: 319 commits, v0.85.0 2026-11-20, ~620★, several maintainers | low: 13 commits, last release v1.4.0 2023-06, ~330★, 1 maintainer | low: 6 commits, v2.6.0 2025-12-19, ~6.1k★, 336 open issues | medium: 38 commits, 2.2.1 2026-06, ~6.1k★ | n/a |

Takeaway: **no existing engine covers 3c+3d (virtual gamepad plus hiding) together with 4a–4c (toggle/turbo/toggle-turbo)**. InputPlumber is the only one with 3c+3d. kanata and keyd are strong on 4/5 but have no gamepad output. input-remapper (Python) is the only one with a feature set close to ours (toggle-turbo, gamepad target, GUI capture), which makes it the best *UX/feature reference*, not a backend.

---

## 2. The hidraw problem (requirement 3d)

What was verified:
- `EVIOCGRAB` works on one evdev input device. hidraw is a separate character device at the HID layer ([kernel hidraw docs](https://docs.kernel.org/hid/hidraw.html)), so grabbing `/dev/input/eventN` does not stop a process that opens `/dev/hidrawN`. This follows from the architecture. The kernel docs do not say it in so many words.
- SDL's HIDAPI drivers open hidraw directly. For example, the Xbox One HIDAPI driver is enabled through `SDL_JOYSTICK_HIDAPI*` hints, and its default comes from `SDL_HIDAPI_DEFAULT` ([SDL_hidapi_xboxone.c](https://github.com/libsdl-org/SDL/blob/main/src/joystick/hidapi/SDL_hidapi_xboxone.c)). Steam's client also reads controllers through hidraw ([hid-steam.c header comment](https://sources.debian.org/src/linux/6.19.6-2/drivers/hid/hid-steam.c)).
- Whether a game *can* open the hidraw node depends on its permissions. Valve's [`60-steam-input.rules`](https://github.com/ValveSoftware/steam-devices/blob/master/60-steam-input.rules) grants `uaccess` on hidraw for Valve, Sony, Nintendo and other devices. I did not find Microsoft (045e) or 8BitDo (2dc8) lines there. Distro rules may add them (**unverified** for Nobara).
- Xbox One over **USB** uses `xpad`, which is not HID, so no hidraw node should exist. Over **Bluetooth** it goes through the HID stack: InputPlumber's `60-xbox_one_bt_gamepad.yaml` uses a `hidraw` source with `driver: microsoft`. The 8BitDo Ultimate 2 config matches `2dc8:6012` on both evdev and hidraw (interface 0) with a DInput capability map, so the hidraw exposure depends on the controller's mode (**unverified** for XInput mode).

**How InputPlumber hides devices** ([src/udev/mod.rs](https://github.com/ShadowBlip/InputPlumber/blob/main/src/udev/mod.rs)):
1. For each source node (event, js, hidraw) of a managed composite device, it writes early and late udev rules to `/run/udev/rules.d/`. The rules match that device and set `MODE="0000"`, `GROUP="root"`, `TAG-="uaccess"`, then run `chmod 000` and `setfacl -b`. The early rule jumps past the uaccess/seat rules.
2. It reloads udev, then **unlinks the node and `mknod`s it again with mode 000**, so clients that already had it open notice and drop it.
3. Optionally (`HIDE_DEVICES_FROM_ROOT=1`) it moves the node to `/dev/inputplumber/sources/`, which hides it even from root processes.
4. It reads the device itself as root and re-emits through its virtual target (uinput Xbox with VID/PID 045e:028e / 0b00 / 0b12, or UHID devices that look like real HID hardware).
5. On stop it restores permissions and removes the rules (`unhide_device`, `unhide_all`).

Implications for us: any engine that hides devices must run privileged (a root daemon or helper) and must clean up reliably, otherwise a crash leaves the controller unusable until replug/reboot. A user-level fallback exists for SDL games: the `SDL_GAMECONTROLLER_IGNORE_DEVICES` and `SDL_HIDAPI_IGNORE_DEVICES` hints ([SDL_hints.h](https://github.com/libsdl-org/SDL/blob/main/include/SDL3/SDL_hints.h)). They are set per game and do not affect Steam Input.

**Local finding:** this machine already has `inputplumber-0.77.7-4.fc44` installed from Nobara's repo, with the service **disabled and inactive**. Upstream is at 0.85.0.

---

## 3. Per-engine notes

### kanata (jtroo/kanata), Rust, LGPL-3.0-only
- **How it works:** a daemon reads one Lisp-like config (`.kbd`). It grabs the selected evdev devices (`linux-dev` paths, or exact names via `linux-dev-names-include/exclude`), runs a layout state machine built on a keyberon fork, and writes to one uinput device. Per-device behaviour within one process is only available through `definputdevices` (name / VID / PID / hash matchers) combined with `switch` conditions (`device-history`). That arrived in v1.12.0, 2026-05. Several processes with different configs are also possible.
- **Pros:** the richest keyboard semantics (tap-hold variants, layers, chords, sequences, `macro` with delays, `macro-repeat`, `dynamic-macro` record/play, virtual keys with `toggle`). Mouse button, wheel and movement output (`movemouse`). Live reload and a TCP server (`change-layer`, `act-on-fake-key … toggle`, `reload`). Very active, large community, cross-platform.
- **Cons:** **no gamepad output** at all. Gamepad *input* was added only in v1.13.0-prerelease (via `gilrs`, 2026-09), is **not grabbed**, and needs a restart to enable. **No absolute mouse on Linux.** Device selection for grabbing is by path or exact name, not VID/PID. A GUI would have to generate `.kbd` text and still needs its own evdev reader for "press a button to identify". TCP key events are outputs, opt-in via `danger-tcp-allow-keylogging`.
- **Integration options:** (a) subprocess with generated config, plus TCP for runtime changes. This is the realistic option. (b) Link the `kanata` crate (lib `kanata_state_machine`, on crates.io), which has no documented stable API. (c) Fork.
- **License impact:** LGPL-3.0 with static Rust linking means users must be able to relink against a modified kanata. In practice that is fine if our app is open source. Fork changes stay LGPL. A subprocess has no impact.

### xremap (xremap/xremap), Rust, MIT
- **How it works:** a daemon with a YAML/JSON config of `modmap` (key-to-key, multipurpose, press/release) and `keymap` (combos and sequences), with `application`, `window`, `device` and `mode` conditions. It grabs keyboards by default, mice with `--mouse`, or whatever `--device` matches.
- **Pros:** good device matching (`ids:0xVID:0xPID`, name substring, path, by-id symlink). Built-in per-app support for KDE Wayland, GNOME, Hyprland, wlroots, niri, COSMIC and X11. MIT license. Active.
- **Cons:** keyboard-centric. **Cannot emit mouse movement or scroll** (movement only as a trigger). **No gamepad** in or out. No toggle or turbo. `sleep` blocks *all* processing. No runtime IPC, only file-watch reload.
- **Integration:** subprocess with generated YAML, or the `xremap` crate with a `Plugin` trait (`on_key_event` only, marked experimental).
- **Borrowable:** device matching code and the KWin/desktop clients. MIT, so they can be copied.

### makima (cyber-sushi/makima), Rust, GPL-3.0
- **How it works:** one TOML file per device, named after the evdev device name, with optional `::app` and `::layout` suffixes. It remaps keys, buttons and some ABS/REL events to keys, sequences, commands, cursor movement and scroll. `GRAB_DEVICE` is a per-device setting.
- **Pros:** handles controllers as *input* (tested on Xbox One, DS4, DualSense…), with stick-to-cursor/scroll, deadzones and sensitivity. Per-app support on KDE via `kdotool`.
- **Cons:** **no gamepad output, no hiding, no toggle/turbo, no delays**. Restart needed to apply config. Name-only matching. Low activity: 2 commits in 12 months, single maintainer.
- **Integration:** subprocess only. Mostly useful as a small (~2.7k LOC) readable example of controller-to-mouse handling.

### InputPlumber (ShadowBlip/InputPlumber), Rust, GPL-3.0-or-later
- **How it works:** a root system daemon (tokio + zbus). *Composite device* YAML configs (`/usr/share/inputplumber/devices`, overridable in `/etc/inputplumber/devices.d`) match source nodes through udev/evdev/hidraw/iio properties. Capability maps normalize the sources. A *profile* (YAML) translates events. Output goes to *target devices*: keyboard, mouse, touchpad, touchscreen, xb360/xbox-series/xbox-elite, DualSense, Steam Deck (uinput and UHID), 8BitDo U2 (UHID), or DBus. Everything is controllable over DBus under polkit.
- **Pros:** the **only engine that solves hiding** (§2) and **emulates real controllers**, including UHID targets that Steam sees as genuine hardware. Ships configs for Xbox One (USB, BT, Elite), 8BitDo Ultimate 2 and Pro 2, DS4/DS5 and many handhelds. Runtime control: `LoadProfileFromYaml`, `SetTargetDevices`, `CreateCompositeDevice`, intercept mode (routes input to a DBus client). Very active, multiple maintainers. Used by Bazzite 44 ([Bazzite docs](https://docs.bazzite.gg/Handheld_and_HTPC_edition/Handheld_Wiki/)). Packaged in Nobara (installed here).
- **Cons:** profiles are **pure translation**. The profile schema (`device_profile_v1.json`) has **no turbo, toggle, macro, delay or tap-hold**. Lua scripting is an open feature request ([#238](https://github.com/ShadowBlip/InputPlumber/issues/238)). Keyboard/mouse support is secondary: evdev sources are classified as touchscreen, joystick or keyboard, and anything else falls back to the gamepad driver, so there is no dedicated mouse source driver. A Razer Tartarus Pro PR ([#518](https://github.com/ShadowBlip/InputPlumber/pull/518)) is still open. It is a system service: if we also grab the same devices, the two will conflict.
- **Integration:** (a) run it as a separate daemon and drive it over DBus. There is no license impact, but its feature ceiling is its profile schema. (b) Contribute turbo/toggle upstream (GPL, active maintainers; acceptance **unverified**). (c) Link or fork, which makes our project GPL-3.0; `lib.rs` is not a published crate. (d) For gamepad turbo, use intercept mode or a DBus target plus `SendEvent` to round-trip events through our process (latency **unverified**).

### evsieve (KarsMulder/evsieve), Rust, GPL-2.0-or-later
- **How it works:** a CLI pipeline: `--input … grab`, `--map`, `--hook`, `--toggle`, `--delay`, `--withhold`, `--merge`, `--output`. Each event passes through the arguments in order. Any event type passes through, so gamepads work. Outputs can set `name`, `device-id` (VID:PID), `bus` and `version`.
- **Pros:** very general and low level, handles any evdev type, and you could build an Xbox-ID uinput device by hand. Domain-based routing.
- **Cons:** configured through CLI arguments only, with no config file or library. The author describes it as "not a tool for keyboard macro's or complex event manipulation". `--oscillate` (turbo), `--rel-to-abs` and `--abs-to-rel` exist only on master; the last release is v1.4.0 from 2023-06. `--control-fifo` supports only `toggle`. Path-based device selection. No hiding.
- **Integration:** subprocess per pipeline, restarted on change.

### keyd (rvaiya/keyd), C, MIT
- **How it works:** a system daemon reads `/etc/keyd/*.conf`. Each file starts with `[ids]` (`VID:PID`, wildcard, exclusions, `k:` and `m:` prefixes to pick the keyboard or mouse node). Layers, overload (tap-hold), oneshot, chords, `macro()` with ms delays, macro auto-repeat. A Unix socket supports `reload`, `bind`, `do` and `input`.
- **Pros:** the `k:`/`m:` prefix addresses exactly the Naga case (same VID:PID, separate keyboard and mouse nodes). Small and fast (README: "<2000 lines of C"). Per-app support via `keyd-application-mapper` (KWin script on KDE). MIT.
- **Cons:** no gamepad. Mouse support is "experimental". No mouse movement output, and scroll remapping only arrived in v2.6.0. Low activity (6 commits in 12 months, 336 open issues). C, so not linkable from Rust in a useful way.
- **Integration:** subprocess with generated `.conf` plus socket commands. Good design reference for device IDs and the IPC surface.

### input-remapper (sezanzeb/input-remapper), Python, GPL-3.0 (reference only)
- **How it works:** a root daemon (DBus) with a GTK GUI. It groups nodes into physical devices (bus+VID+PID+phys). Each preset maps input combinations to keys or to a macro language (`key`, `wait`, `repeat`, `toggle`, `hold`, `mouse`, `mouse_xy`, `wheel`, `if_tap`, `mod_tap`, variables…). Targets are virtual `keyboard`, `mouse`, `gamepad` and `keyboard + mouse`.
- **Relevance:** it is the closest feature match to our spec. `toggle(macro)` is exactly toggle-turbo, and its GUI has the device list and "press a button" recording flow. Its gamepad target is a generic uinput device (BTN_SOUTH..THUMBR, 6 axes, hat) with no Xbox VID/PID, and it does not hide hidraw. Use it as the UX and semantics reference. Python and GPL rule it out as a backend for a Rust app.

---

## 4. Custom engine: scope estimate

Built on [`evdev`](https://github.com/emberian/evdev) 0.13 (Apache-2.0 OR MIT, tokio event streams, uinput builder, used by kanata, xremap, makima and InputPlumber), plus `udev`/`tokio-udev` for hotplug, `zbus` for IPC, and optionally `uhid-virt`. LOC figures are rough order-of-magnitude guesses, not measurements.

| Component | Effort | Learn / borrow from |
|---|---|---|
| Device discovery, hotplug, node grouping, listing VID/PID/name/phys/capabilities | S (~400 LOC) | xremap `device.rs` (MIT, copyable); keyd `k:`/`m:` idea; input-remapper group key |
| Grab + async read loop, clean ungrab on exit or crash | S (~200) | kanata grab/ungrab/grab workaround (Lenovo quirk comment in `linux.rs`) |
| Virtual kb + mouse (rel, wheel, hi-res wheel) | S (~200) | makima `virtual_devices.rs`, kanata `linux.rs` |
| Virtual Xbox gamepad (uinput, 045e:028e, axes, FF passthrough) | M (~400) | InputPlumber `target/xpad.rs` (read for the design; copying makes us GPL) |
| UHID controller emulation (only if uinput is not enough for Steam) | L (~800+) | InputPlumber `target/ultimate_2.rs`, `steam_deck_uhid.rs` |
| Hiding physical controllers (udev rules in `/run`, chmod/ACL, node re-create, guaranteed restore), privileged helper | M (~300 + packaging) | InputPlumber `udev/mod.rs` (approach only) |
| Mapping core: toggle, turbo, toggle-turbo, timers, per-binding state | M (~600) | input-remapper macro semantics; kanata vkeys |
| Macros: per-step delays, rel mouse, cancellation, recording | M (~500) | kanata `macro`/`dynamic-macro`; input-remapper `wait`/`mouse_xy` |
| Tap-hold, double-tap, layers (phase 2) | L (~1000+, edge cases) | kanata/keyberon (LGPL); keyd overload docs (MIT) |
| Absolute pointer on KDE Wayland | ? needs a spike | Options: uinput ABS pointer device (libinput supports absolute pointers; KWin multi-monitor mapping **unverified**), KWin `org_kde_kwin_fake_input.pointer_motion_absolute` (since protocol v3, client authorization **unverified**), portal `RemoteDesktop.NotifyPointerMotionAbsolute` (user consent) |
| IPC for GUI: device list, capture mode, load profile, status | M (~400) | InputPlumber DBus surface; keyd socket commands |
| Per-app profiles on KDE (phase 2) | S–M (~300) | xremap `client/kde`, keyd-application-mapper KWin script (MIT) |

Rough MVP total: about **3–4k LOC**, excluding tap-hold/layers and UHID. The two hard parts are the gamepad/hiding work (privileges, controller-mode quirks) and tap-hold correctness.

---

## 5. Realistic options

### Option A: Custom engine for everything (evdev crate)
- **For:** one Rust codebase that is the library the GUI links, so capture, device listing and live changes are native. All of requirements 1–6 are reachable. License is ours.
- **Against:** most work. The controller side (virtual Xbox, hiding, BT/2.4G/mode quirks, a privileged helper with reliable cleanup) duplicates what InputPlumber already does well. Tap-hold done right is subtle.
- **Risk:** the hiding helper bricking a controller until replug if cleanup fails. Steam possibly needing UHID rather than uinput for some flows (**unverified**).

### Option B: Custom engine for kb/mouse (+ gamepad-to-kb/mouse) + InputPlumber for controller virtualization/hiding
- **For:** InputPlumber already handles hiding, Xbox One BT, 8BitDo U2 and real-controller emulation, and is already installed on this machine (0.77.7, disabled). We drive it over DBus (no license coupling) and keep our own engine small.
- **Against:** InputPlumber profiles cannot do turbo, toggle or macros, which are core requirements for buttons. Controller turbo would need either an upstream contribution (GPL, active project) or round-tripping events through our process via intercept mode / `SendEvent` (latency **unverified**). It adds a second root daemon, polkit, and grab conflicts to manage. Behaviour tracks InputPlumber releases (still 0.x).

### Option C: kanata as backend for kb/mouse (generated config + TCP), plus A or B for controllers
- **For:** best-in-class tap-hold, layers, macros, `macro-repeat` and `dynamic-macro` for free. Very active upstream. Live reload and TCP layer/vkey control.
- **Against:** no gamepad output, no absolute mouse on Linux, name/path-based grabbing, LGPL. A GUI-to-`.kbd` generator is a translation layer we must keep in sync with kanata's syntax, and we still need our own evdev code for device listing and capture. Toggle-turbo would be a composition of vkeys and `macro-repeat` (**unverified**). It solves the part of the problem (phase-2 keyboard semantics) that matters least for the stated MVP.

**Which looks strongest (not a decision):** a custom core looks unavoidable. No engine combines toggle-turbo, gamepad output and hiding, and the GUI needs its own evdev access for capture anyway. Between A and B, the open question is whether controller turbo/toggle is in the MVP. If it is, B loses most of its advantage unless InputPlumber accepts turbo/toggle upstream. In that case A, with InputPlumber's hiding *approach* reimplemented, looks strongest, and B stays a fallback for exotic controllers. Kanata is best treated as the design reference for phase-2 tap-hold/layers rather than as the backend.

Suggested spikes before deciding (each ≤1 day): (1) uinput Xbox device with 045e:028e: does Steam/Proton/SDL accept it, and does hiding the BT Xbox hidraw remove duplicates? (2) Absolute pointer on KWin via uinput ABS vs fake-input. (3) Enable the installed InputPlumber with an Xbox One BT pad and check the hiding and target behaviour.

---

## Sources

**kanata:** [repo](https://github.com/jtroo/kanata) · [config.adoc](https://github.com/jtroo/kanata/blob/main/docs/config.adoc) (linux-dev, definputdevices, macro-repeat, dynamic-macro, setmouse, TCP, Game controllers / Limitations) · [gamepad input PR #2186](https://github.com/jtroo/kanata/pull/2186) · [definputdevices PR #1989](https://github.com/jtroo/kanata/pull/1989) · [setmouse issue #371](https://github.com/jtroo/kanata/issues/371) · [crates.io/crates/kanata](https://crates.io/crates/kanata) · [src/oskbd/linux.rs](https://github.com/jtroo/kanata/blob/main/src/oskbd/linux.rs)

**xremap:** [repo/README](https://github.com/xremap/xremap) · [feature matrix](https://github.com/xremap/xremap/blob/master/doc/reference_feature_matrix.md) · [actions](https://github.com/xremap/xremap/blob/master/doc/reference_actions.md) · [key names (mouse)](https://github.com/xremap/xremap/blob/master/doc/reference_key_names.md) · [scripting/Plugin](https://github.com/xremap/xremap/blob/master/doc/reference_scripting.md) · [src/device.rs](https://github.com/xremap/xremap/blob/master/src/device.rs)

**makima:** [repo/README](https://github.com/cyber-sushi/makima) · [src/virtual_devices.rs](https://github.com/cyber-sushi/makima/blob/main/src/virtual_devices.rs)

**InputPlumber:** [repo](https://github.com/ShadowBlip/InputPlumber) · [docs site](https://shadowblip.github.io/InputPlumber/) · [usage.md](https://github.com/ShadowBlip/InputPlumber/blob/main/docs/usage.md) · [src/udev/mod.rs (hiding)](https://github.com/ShadowBlip/InputPlumber/blob/main/src/udev/mod.rs) · [composite_device/mod.rs (hide call)](https://github.com/ShadowBlip/InputPlumber/blob/main/src/input/composite_device/mod.rs) · [target/xpad.rs](https://github.com/ShadowBlip/InputPlumber/blob/main/src/input/target/xpad.rs) · [target/ultimate_2.rs](https://github.com/ShadowBlip/InputPlumber/blob/main/src/input/target/ultimate_2.rs) · [source/evdev.rs](https://github.com/ShadowBlip/InputPlumber/blob/main/src/input/source/evdev.rs) · [8BitDo U2 config](https://github.com/ShadowBlip/InputPlumber/blob/main/rootfs/usr/share/inputplumber/devices/60-8bit_do_ultimate_2.yaml) · [Xbox One BT config](https://github.com/ShadowBlip/InputPlumber/blob/main/rootfs/usr/share/inputplumber/devices/60-xbox_one_bt_gamepad.yaml) · [device_profile_v1 schema](https://github.com/ShadowBlip/InputPlumber/blob/main/rootfs/usr/share/inputplumber/schema/device_profile_v1.json) · [dbus manager.rs](https://github.com/ShadowBlip/InputPlumber/blob/main/src/dbus/interface/manager.rs) · [Lua scripting #238](https://github.com/ShadowBlip/InputPlumber/issues/238) · [Razer Tartarus PR #518](https://github.com/ShadowBlip/InputPlumber/pull/518) · [Bazzite Handheld Wiki](https://docs.bazzite.gg/Handheld_and_HTPC_edition/Handheld_Wiki/)

**evsieve:** [repo/README](https://github.com/KarsMulder/evsieve) · [arguments/oscillate.rs](https://github.com/KarsMulder/evsieve/blob/main/src/arguments/oscillate.rs) · [control_fifo.rs](https://github.com/KarsMulder/evsieve/blob/main/src/control_fifo.rs)

**evremap:** [repo](https://github.com/wez/evremap)

**keyd:** [repo/README](https://github.com/rvaiya/keyd) · [keyd.scdoc](https://github.com/rvaiya/keyd/blob/master/docs/keyd.scdoc) · [CHANGELOG](https://github.com/rvaiya/keyd/blob/master/docs/CHANGELOG.md) · [keyd-application-mapper](https://github.com/rvaiya/keyd/blob/master/scripts/keyd-application-mapper) · [vkbd/uinput.c](https://github.com/rvaiya/keyd/blob/master/src/vkbd/uinput.c)

**input-remapper:** [repo](https://github.com/sezanzeb/input-remapper) · [macros.md](https://github.com/sezanzeb/input-remapper/blob/main/readme/macros.md) · [usage.md](https://github.com/sezanzeb/input-remapper/blob/main/readme/usage.md) · [global_uinputs.py](https://github.com/sezanzeb/input-remapper/blob/main/inputremapper/injection/global_uinputs.py) · [groups.py](https://github.com/sezanzeb/input-remapper/blob/main/inputremapper/groups.py)

**Platform:** [kernel hidraw](https://docs.kernel.org/hid/hidraw.html) · [SDL_hidapi_xboxone.c](https://github.com/libsdl-org/SDL/blob/main/src/joystick/hidapi/SDL_hidapi_xboxone.c) · [SDL_hints.h](https://github.com/libsdl-org/SDL/blob/main/include/SDL3/SDL_hints.h) · [steam-devices udev rules](https://github.com/ValveSoftware/steam-devices/blob/master/60-steam-input.rules) · [hid-steam.c](https://sources.debian.org/src/linux/6.19.6-2/drivers/hid/hid-steam.c) · [KDE fake-input protocol](https://invent.kde.org/libraries/plasma-wayland-protocols/-/blob/master/src/protocols/fake-input.xml) · [xdg-desktop-portal RemoteDesktop](https://github.com/flatpak/xdg-desktop-portal/blob/main/data/org.freedesktop.portal.RemoteDesktop.xml) · [libinput absolute axes](https://wayland.freedesktop.org/libinput/doc/latest/absolute-axes.html) · [evdev crate](https://github.com/emberian/evdev)

**Others mentioned:** [hhd](https://github.com/hhd-dev/hhd) · [sc-controller](https://github.com/C0rn3j/sc-controller) · [kmonad](https://github.com/kmonad/kmonad) · [keymapper](https://github.com/houmain/keymapper) · [AntiMicroX](https://github.com/AntiMicroX/antimicrox)
