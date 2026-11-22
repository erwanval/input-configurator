# Input Configurator — Specification

> Status: **functional spec frozen for v1**, except items marked **[OPEN]**. Technical choices (toolkit, IPC, exact file schema…) are decided in roadmap item **T** and recorded in `docs/adr/`, which also holds the reasons behind the choices below. Where this spec and the mockup (`mockups/v3/`) disagree, **this spec wins**; the mockup's visual styling (colours, icons) is not final (roadmap M6).
>
> Licence: **MIT**.

## 1. Vision

Remap buttons of keyboards, mice and game controllers on Linux, with **ease of use as the top priority**: see your device, click the button, choose what it does. No config files, no jargon, no bloat.

References:
- *input-remapper*: capable, but poor UX (abstract device/preset lists, text-based mapping syntax).
- *Razer Synapse*: good visual UX (click on a picture of the device), but no Linux support and heavy with unrelated features (lighting, cloud, accounts, ads).

## 2. Audience and distribution

- Primary user: the author. Secondary: a few friends. Public release possible later, not a goal.
- Consequence: device coverage beyond our own hardware is best-effort; we don't build infrastructure (device database website, telemetry, update servers…) for a public audience. The in-app update (§6.3) only uses GitHub Releases.
- **Who runs it:** the author and friends use **Fedora and Bazzite** (both Fedora-based; Bazzite is immutable). SteamOS is nice to have, not a priority.
- **Updates:** either a one-click update from inside the app (it downloads and installs the new version itself, like Discord), or updates through the package manager. A link to a release page that needs manual download and copying is not enough.
- **Distribution: a self-installing download with a one-click in-app updater** (§6.3, ADR 0002). Exact download form (single file or archive) is settled in roadmap item T0.

## 3. Platform scope

| | v1 | Later |
|---|---|---|
| Linux, KDE Plasma Wayland | ✅ primary target (reference test machine: Nobara, see `AGENTS.md`) | |
| Linux, other desktops (GNOME, wlroots, X11) | ✅ expected to work: the core works below the display server | Desktop-specific features (per-app profiles) |
| Windows / macOS | ❌ | Core logic kept platform-agnostic, but **no promise** |

## 4. Hardware support

### 4.1 Tiers

1. **Reference devices (must work perfectly):** Razer Naga Trinity, Logitech G910, Xbox One controller.
2. **Planned devices:** 8BitDo Ultimate 2 Wireless, Steam Controller (newer model), generic 12-side-button MMO mice.
3. **Everything else:** works through the generic path (§4.2) without dedicated code.

### 4.2 Generic vs device-specific

- **Generic path (all devices):** Linux evdev input → remapping → uinput virtual output. Covers the vast majority of devices with zero device-specific code.
- **Per-device grab:** a mapping applies only to the device it was made for.
- **Recognising a physical device** (so it gets its presets and Global buttons back):
  1. By **VID:PID + serial (`uniq`)** when the serial is usable: non-empty, not all zeros, not marked unreliable for that model in its device definition (the Naga Trinity's `00000000001A` looks fixed in firmware), and not shared by two connected devices of the same model.
  2. Otherwise by **model alone** when only one device of that model is known: it keeps its settings whatever USB port it's plugged into.
  3. Only for two identical devices without a usable serial: by **USB port path** (e.g. `usb-0000:00:14.0-3.1.1`). Swapping their ports swaps their settings; the device's tooltip says so.
  - `phys` suffixes like `gip0.0` (xone adapter slots) are never used for identity. Each of its evdev nodes is identified by its **USB interface number** (the `/inputN` suffix of `phys`), **never by node name** (see the Naga note in §4.3). Remapping the Naga's side button `1` never affects the keyboard's `1`.
- **Device-specific modules** only when unavoidable:
  - *Unlock* hidden inputs (G910: G-keys emit F1–F9 until switched to software mode via a vendor command).
  - *Hardware features* (DPI on the Naga).
- **Device visuals are data, not code:** one description file (button IDs ↔ positions) + one SVG drawing per device. Our own drawings, **no vendor images** (copyright).
- **Fallback for unknown devices:** a generic layout (generic mouse / keyboard / gamepad) + **"press the button you want to change"** detection, which works for every device.

### 4.3 Known device notes

| Device | Notes | Risk |
|---|---|---|
| Naga Trinity | **Verified** (see `spikes/README.md`):<br>• Side panel = USB interface 2, keys `1`…`=`. Match by VID:PID + interface; the node *named* "Keyboard" is not it.<br>• Panel swaps are reported on hidraw interface 1 (`05 0e <00/01/02/03>`). They need debouncing, and the panel isn't reported at startup.<br>• 7-button panel = keys 1–7.<br>• The 2-button panel's buttons emit nothing (later, Razer protocol).<br>• DPI via Razer protocol: **not yet tested**. | Low |
| G910 | **Verified:** HID++ 2.0 on hidraw interface 1.<br>• GKEY feature (0x8010) fn 2 `01` unlocks G1–G9; they then report as HID++ notifications.<br>• M1–M3 (0x8020) and MR (0x8030) report there without any unlock. | Low |
| Xbox One controller | Author connects through the **Xbox Wireless Adapter** (`045e:02fe`) with the `xone` driver (GIP protocol, not HID): **no `hidraw` node**, so games can't read around our grab. **Verified in Ember Knights (Proton):** virtual "Xbox 360 pad" with pass-through + turbo / toggle-repeat works. The grabbed real pad is still *listed* (silent) next to the virtual one ("ghost"); harmless when players join by pressing a button. **v1 decision:** a small root helper hides the real pad while it's remapped, so no game sees the ghost (`docs/adr/0001-root-helper-for-controller-hiding.md`, §6.3). Steam Input must be off for that game. Rumble forwarding is still to do. | Medium |
| 8BitDo Ultimate 2 | **Not owned yet; spike planned once the author has one.** Has back paddles: its drawing must show them. Reportedly not exposed separately in XInput mode, only in D-Input mode / Bluetooth; behaviour differs with the 2.4 GHz dongle (unverified, to check in the spike: what the paddles emit in each connection mode). In a mode where the paddles emit nothing, the drawing still shows them, **greyed**, with a tooltip saying to switch the controller to a mode where they work (same approach as the Naga's 2-button panel). Reportedly, in XInput mode it identifies as a generic Xbox 360 pad (`045e:028e`, the same id as our virtual pad): then it can't be recognised as an 8BitDo and each mode is a separate device (presets move between modes with *Convert to…*); to check in the spike. | Medium–high, possibly firmware-limited |
| Steam Controller (newer model) | **Not owned yet; spike planned once the author has one.** Unverified, to check in that spike: Steam reads it directly over hidraw (as with earlier Valve devices), so while it's remapped the root helper must hide its hidraw node too and Steam Input won't see it; trackpads and gyro are analog/2D inputs that only pass through in v1, like sticks; whether its back buttons are exposed as separate buttons; which kernel driver handles it, and what it emits without the Steam client. | Medium–high |

## 5. Features

### 5.1 v1 scope

#### Remapping model

Each physical input gets **one Action** plus **one Behaviour**. Keeping the two independent keeps the UI simple and the combinations powerful.

**Actions** (what is sent):
- Key / key combination (e.g. `Ctrl+C`)
- Mouse button, wheel
- Gamepad button (controller output). LT / RT count as buttons here: sent fully pressed, then fully released. **No stick output in v1** (no "key → stick direction").
- Macro (§5.1 Macros)
- DPI change (devices with DPI support):
  - **Set DPI stage X** (stays until changed);
  - **Next / previous DPI stage**;
  - **Hold for DPI X** ("sniper" button): DPI X while the button is held, back to the previous DPI on release.
- Profile switch: whole profile (X / next / previous) or only this device's preset: a fixed preset X, or **cycle** through a list of this device's presets picked and ordered in the button editor. Works from any button: G910 M1–M3 or G1–G9, mouse 5, controller button… A device-preset switch from a button is **temporary** (§5.2 Profiles and state).
- Disabled (button does nothing)
- Default (pass-through, unchanged)

**Behaviours** (when / how it is sent):

| Behaviour | Press | Release | Press again |
|---|---|---|---|
| **Normal** | action starts (held) | action stops | — |
| **Toggle** | action starts (held) | nothing | action stops |
| **Turbo** | action repeats at rate R | repeating stops | — |
| **Toggle-turbo** | action starts repeating at rate R | nothing | repeating stops |

- Turbo interval configurable per button: **default 100 ms (10/s)**. Either a *fixed* value, or a *random* value drawn each repetition from a range (e.g. 90–110 ms).
- For a Macro action: *Normal* = play once; *Turbo* = loop while held; *Toggle-turbo* = loop until pressed again (so the editor offers 3 choices, not 4).
- Behaviours apply to **every input type, controllers included** (turbo/toggle on gamepad buttons is required). Which behaviours each *action* allows is in §5.2 Behaviours.
- **Later (not v1):** tap-vs-hold, double-tap, layers / shift button (Razer "Hypershift").

#### Macros

- **Macros have their own tab:** a list of macros on the left and the editor on the right. "Used by" shows which buttons use a macro.
- **From a button:** *Edit* or *Record a new macro for this button* opens the Macros tab with a "back to <button>" banner. *Save & go back* returns to that button (and assigns the macro if it is new). *Cancel* returns without changes.
- **Explicit Save, Discard, Undo and Redo** in the macro editor. Macros are edited as a draft, unlike button mappings, which apply instantly. Leaving with unsaved changes asks for confirmation.
- **Recorder:** press Record, perform the actions, press Stop. New steps are inserted after the selected step, or at the end.
- **Quick-record shortcut** (Settings): configurable as a key combination or any device button (default suggestion: G910 `MR`). When it's a single device button, the drawing marks that button "Quick record (set in Settings)", read-only; a key combination gets no marker. Works anywhere, including in games. Saves a "Quick recording N" macro. Optional: the next button pressed gets the macro, like Logitech's MR. Optional desktop notification.
- **Deleting a macro** is blocked while at least one button uses it. The delete dialog lists those buttons ("Used by") and offers **Unbind from all buttons and delete**. Unbinding resets each of those buttons to its *Default* action (and *Normal* behaviour).
- **Editor:** a timeline plus a list of steps. Select a step to edit its type and value inline. Steps can be moved up/down, duplicated or deleted.
  - **Down/up pairs are visibly linked:** the editor makes it obvious which *key up* belongs to which *key down* (same for mouse buttons), e.g. by highlighting the pair when one of them is selected. Exact design in the mockup update (roadmap M4, step 0).
  - **Multi-select:** click selects one step, Ctrl+click adds or removes one, Shift+click selects a range, Ctrl+A selects all. On the timeline, holding the left button and dragging draws a box; the steps inside it are selected on release.
  - On a selection: **delete, duplicate** (copies go right after the last selected step, same order), **move up/down**, **copy / paste** (also into another macro). With several steps selected, the inline editor shows only the shared fields: the "then wait" delay and, for taps and clicks, the hold time. Each operation is one undo step.
  - **Complete pairs by default:** selecting one half of a down/up pair for delete, duplicate, copy or cut includes its partner automatically (shown with the pair highlight). A move that would put a *key up* before its *key down* is blocked.
  - **"Allow unsafe macro"**, a checkbox **per macro** in its editor: turns off the automatic pair completion and allows a *key up* before its *key down*, so incomplete pairs can exist. Incomplete pairs are highlighted (colour or a small warning icon; style decided in the mockup update), a tooltip explains the risk (a key stays held until the macro ends), and the Macros list marks unsafe macros. The end-of-run release (§5.2 Macros) **still applies**: an unsafe macro never leaves a key held after it ends.
- **Step types:** key down/up, key tap (with its hold time), mouse button down/up/click (with its hold time), wheel, delay, mouse move.
- **Delays**, selectable per macro, editable per step:
  1. *Recorded*: keep real timings (default for recording);
  2. *Fixed*: same delay between every step;
  3. *Per-step*: each delay set by hand.
- **Mouse in macros:**
  - *Relative movement* ("move 120 units right"): v1. **Approximate:** the desktop applies pointer acceleration, so units are not pixels. The UI says "units" and points to absolute moves for exact positions.
  - *Absolute position* ("move cursor to 1200,640"): v1 on KDE. **Verified:** 0 px error across both screens; reading the cursor through KWin takes about 24 ms.
- Not in v1: text-typing macros (keyboard-layout dependent), conditional/scripted macros.

> **Wayland caveat on absolute mouse position:** working at the evdev level, we only see relative mouse deltas, never where the cursor actually is, and Wayland does not let ordinary apps read the global cursor position.
> - *Playback* works: a virtual absolute-pointer device whose axis range equals the whole screen layout (KWin maps it onto all monitors). It must be recreated when the layout changes.
> - *Recording* positions needs help from the compositor. On KDE, a KWin script / D-Bus can report the cursor position, so this is KDE-specific. A fallback is a "pick position" overlay in the GUI.

#### Profiles

Two levels:
- **Preset**: the mappings of *one device* (e.g. Naga "Action games", G910 "Ember Knights").
- **Profile**: picks *one preset per device* (e.g. profile "Ember Knights" = Naga "Action games" + G910 "Ember Knights" + Xbox "Turbo A / RB").

Rules:
- A preset can be **shared** by several profiles: one mouse preset for several games, with a different keyboard preset for each. The UI shows "Shared with …" so you know an edit affects other profiles.
- **First edit of a shared preset asks first.** The dialog lists the affected profiles and offers:
  - **Make a copy for "<profile>" only** (listed first as the safest): creates "<preset> (<profile>)" with the change, used only by the current profile.
  - **Apply to all N profiles:** edits the shared preset, and won't ask again for that preset until the app restarts.
  - **Cancel** discards the change.
- **No preset:** every device has a built-in, read-only "No preset", meaning the device's own keys with **no interference from the app at all**: nothing grabbed, no device state changed, global buttons inactive. The device shows **Native** and every button shows its default. Useful when a game misbehaves with a remapped device. It can't be edited, renamed or exported. It is the starting point for *New preset* and the default in a *New profile* for every device **without** Global buttons (devices with Global buttons start on *No preset (except Global buttons)*, so a new profile is never a dead end for them). When it's active, the button editor shows a "Create a preset" call to action instead of editing controls.
- **Global buttons (per device):** in the button editor (Devices tab), a switch **"Global button"** (hint: "same in every profile") makes the button's mapping belong to the device itself instead of the preset. Any action and behaviour is allowed. The term is always "Global button" in the UI and in this spec.
  - A Global button applies in every profile and every preset of that device, **except No preset**. It takes priority over the preset's mapping for that button; the preset's mapping is kept, shown greyed as "replaced by the Global button", and comes back when the switch is turned off.
  - Global buttons have a distinct marker on the device drawing.
  - They are stored per physical device, so two identical co-op pads can differ.
- **No preset (except Global buttons):** a second built-in, read-only preset, offered for devices that have Global buttons. Global buttons work; every other button keeps the device's default and can't be remapped. Global buttons are clearly marked on the drawing. The device shows **Remapped** (the service interferes, even if only for those buttons).
- **"No way back" warning:** the GUI warns when a profile-switch or preset-cycle action leads somewhere it can't be reversed from a button, e.g. M1 switches to a profile where the G910 is on No preset, or a cycle reaches a preset where that button doesn't cycle. Example message: "In Desktop, no button switches profile; use the tray to come back." Global buttons avoid this, on any preset except No preset.
- **Converting a preset to another device** (v1): *Convert to…* on a preset, then pick a target device (any model of the same kind: controller → controller, keyboard → keyboard, mouse → mouse). It creates a **new** preset for the target, e.g. "Turbo A (8BitDo)", and never changes the original.
  - Inputs are matched by their **standard role** from the device definitions (Linux standard gamepad codes: A = `BTN_SOUTH`, LB = `BTN_TL`…; standard key codes for keyboards; standard mouse buttons). Mappings, behaviours, intervals and trigger press points (as a percentage) carry over.
  - A preview lists three groups before anything is created: **Converted** (inputs on both devices), **Not on the new device** (listed and dropped, never silently, e.g. G-keys when converting to a plain keyboard), and **New on this device** (start at *Default*, e.g. 8BitDo paddles).
  - Converting to another device of the **same model** copies the preset as is (e.g. for a second identical pad).
- **Trying changes safely:** *Duplicate preset "X"* creates "X (copy)" and makes it active in the current profile. To go back, pick the original preset from the same menu.
- **Multi-select in item lists** (Macros list, Profiles list, presets in the Preset menu), with the same Ctrl/Shift/Ctrl+A rules as the macro steps:
  - **Delete:** each item follows its own deletion rule (§5.2 Profiles and state, §5.1 Macros). Items still in use are listed with their "unbind and delete" option; the others are deleted.
  - **Export:** opens the export dialog with the selected items checked.
- **Long lists:**
  - The profile list can be sorted A–Z or in a custom order (drag ⋮⋮). The same order is used in the title-bar menu and the tray.
  - The profile list has a filter field, and so does the title-bar menu.
  - The tray shows the first 7 profiles plus "More profiles…".
  - Lists of names (e.g. "Shared with …", "Used by …") show at most 2–3 names plus a "+N" badge, with the full list in a tooltip.
- Switching:
  - the whole profile: from the title bar, the tray icon, or any button with a *Profile* action;
  - one device's preset on its own: from the device's Preset menu, or any button with a *Profile → this device's preset* action (e.g. G910 M1–M3).
- **Export:** one dialog, opened from a preset, a profile or Settings (pre-checked accordingly).
  - Checkboxes per profile, preset (grouped by device), macro and **device settings** (a device's name and Global buttons), with *Check all / Uncheck all* and *All / None* per section.
  - Macros used by an exported Global button are included automatically, like those of presets.
  - On import, device settings apply to a connected or known device of the same model; if there are several (co-op pads), the user picks which. If that device already has Global buttons, it's a conflict like any other item.
  - Presets and macros needed by a checked item are included automatically, marked "needed by X".
  - Pick the destination folder (system folder picker) and the file name.
- **Import:** pick a file, then a checklist of everything it contains, with *Check all / Uncheck all*.
  - **Conflict = same id or same name.** Conflicting items get an amber marker that says which: *"Same item (from an earlier import)"* (same id, even if renamed on either side) or *"Different item with the same name"*. Per-item choice:
    - **Overwrite:** replaces the content but **keeps the existing item's id**, so everything that uses it keeps working; references inside the imported file are redirected to it.
    - **Keep both:** the imported item gets a **new id** and the name "Name (copy)" ("Name (copy 2)"… if taken).
    - **Skip** ("use mine"): references inside the imported file to the skipped item are redirected to the existing one (e.g. a friend's profile imported with *your* "FPS" preset).
  - **Dependencies** mirror export: an item needed by a checked item is checked automatically and marked "needed by X". It can be unchecked only if the same item (same id) already exists, so no imported item ever points at nothing.
  - Bulk buttons: *Overwrite all*, *Keep both for all*, *Skip all conflicts*.
  - "Only show conflicts" filter. *Abort* leaves everything unchanged.
  - **"Export a backup before import"** checkbox, **checked by default**: before anything is imported, a **full** export (every profile, preset, macro and device settings) is saved to `~/.config/input-configurator/backups/` as `before-import-<date>-<time>.icx`. The last **10** are kept; older ones are deleted automatically.
- **Backups** (Settings → Backup & sharing): a list of the saved backups (date, and what created it, e.g. "before importing friends.icx"). A backup is an ordinary `.icx` file, so it can be used two ways:
  - **Restore** (from this list): replaces the **entire** configuration (profiles, presets, macros, device settings) with the backup, i.e. a true rollback, including removing items added since. A backup of the current state is saved first, so a restore can itself be undone. Switching to the restored active profile follows the usual rule (macros and repeats stopped, everything released). App settings (tray, quick-record shortcut…) are not part of backups and stay unchanged.
  - **Import** (like any `.icx`): merges chosen items into the current configuration, e.g. to get back one preset deleted last week without losing everything changed since. Items added since the backup are not removed.
  - **Keyboard layout check:** the `.icx` records the exporter's keyboard layout. If it differs from the importer's and the file contains key actions, import warns and offers both:
    - **Keep the same physical keys** (best for games: WASD stays WASD, but an AZERTY Ctrl+Z becomes Ctrl+W on QWERTY);
    - **Keep the same characters** (best for shortcuts: Ctrl+Z stays Ctrl+Z, but key positions move).
- File format: a single `.icx` file, which is a TOML document (see §6.5).
- Per-application automatic switching: **later**.

#### DPI

- Set DPI stages and current stage for supported mice (Naga Trinity first). DPI settings belong to the device preset.
- Naga DPI uses the Razer protocol: **not yet verified on hardware** (first task of roadmap M2).
- **Volatile only:** DPI is written to the mouse's working memory, never to its onboard storage (the Razer protocol's "no store" variant), so a replug or power cycle always gives the mouse back its own settings. The service reads the current DPI when the mouse connects and restores it for No preset, pause, emergency stop and clean exit.

#### Safety

- **Emergency key combination** (fixed, not remappable, works whatever the config) that immediately releases all devices and stops all macros / turbos. It is detected on the *physical* keys before any remapping, on any keyboard. On grabbed keyboards, Backspace is held back so the desktop doesn't act on the combo (exact rule in §5.2 Emergency stop and failures). **Decided: hold `Ctrl+Alt+Backspace` for 2 seconds.** It exists on every keyboard, holding prevents accidental triggers, and it doesn't collide with KDE shortcuts.
- **What the emergency stop does:** cancels every macro and repeat, releases every key or button the virtual devices hold, ungrabs every device, puts the G910 back in hardware mode, restores the mouse's DPI, un-hides real controllers, and destroys the virtual devices. The service then stays **paused** (same state as "Pause remapping") until the user resumes from the tray or the GUI. It shows a desktop notification.
- **Detection:** the service reads *every* keyboard, grabbed or not, to see the combo. It can only swallow the keys on grabbed keyboards; on others the desktop also sees Ctrl+Alt+Backspace, which is harmless on KDE.
- If the service crashes or stops, devices are released: the kernel does this automatically when the grabbing process dies. Repeating actions must never outlive the service. On a clean exit, the service also restores the G910's hardware mode and the mouse's DPI. A *hung* service is handled too (§5.2 Emergency stop and failures).
- Mapping changes are applied live, no restart needed.
- **Live feedback** in the Devices view: while the GUI is open, pressing a button shows a small strip with what it does, e.g. *"Side 3 → Ctrl+C"* or *"Side 3 → A, repeating 9.8/s"*. Since virtual devices can't be read back, the engine reports what it emits over IPC. The stream exists only while a GUI is connected and is **never written to a log** (it contains keystrokes).
- A full **Test** view (raw events and emitted events side by side, scrolling like a log) is part of **v1**. Where it lives in the UI is designed in the mockup update (roadmap M4, step 0). Same stream rules as live feedback.

### 5.2 Detailed behaviour rules

These rules are normative: they settle cases the mockup doesn't show.

**Default action.** *Default* means "what this input does with No preset" (the device's own behaviour). A preset with no changes behaves exactly like No preset.
- G910 G1–G9: with No preset the G-keys are **not unlocked**, so they type F1–F9 (hardware). With *No preset (except Global buttons)* they're unlocked only if a Global button is on a G-key. In any other preset the service unlocks them, and *Default* for G1–G9 means "emit F1–F9", so unchanged keys keep working. M1–M3 and MR send nothing on their own, so their *Default* is "nothing". (The mockup's "Default: Nothing" for G-keys is wrong.)
- Naga: the two buttons behind the wheel currently emit **mouse buttons 4/5** (BTN_SIDE / BTN_EXTRA), not DPI changes. The UI names them "Button behind wheel (front/back)", and their *Default* is what they emit. DPI change is an action the user can assign to them. (The mockup's "DPI up/down" labels are wrong.)

**Presses, releases and grabs.**
- **A release goes to whatever handled the press.** Once a physical press has started an action, its release ends that same action, even if the mapping, the preset or the profile changed in between (live edit, profile switch, cycle preset…). Example: M1 switches profile on press; its release does nothing in the new profile.
- **Outputs are reference-counted.** A virtual key or button stays pressed as long as at least one source holds it (a physical input, a toggle, a turbo, a macro). Example: two buttons mapped to Ctrl; press both, release one: Ctrl stays held. A real pad's A and a key mapped to pad A combine the same way.
- **When a source stops**, everything it held is released: device unplugged, profile or preset switch, pause, emergency stop. A device that disappears releases every output its inputs were holding.
- **Grab policy:** the service grabs an evdev node only when the active preset has at least one non-*Default* mapping on that node. Exceptions: co-op pads (Controllers) and key capture (Keys). Examples: a G910 preset that only changes G-keys grabs no evdev node (G-keys arrive over hidraw); a Naga preset that only changes side-panel keys grabs only the side-panel node, so pointer motion is untouched.
- **The service never reads or grabs its own virtual devices.** It recognises them by their sysfs path (under `/devices/virtual/`) plus a `phys` string of its own, never by name. This matters most for virtual pads: the user can read them, and they look exactly like a real Xbox 360 pad.

**Behaviours.**
- Turbo interval = one full press+release period: 100 ms means 10 presses/s, held for 50 ms and released for 50 ms. The first press is emitted **immediately** on the physical press.
- **Minimum interval 40 ms** (25/s), so each repeat is held at least 20 ms and released at least 20 ms. Shorter presses can fall between two frames of a game running at 60 fps and be missed.
- Random interval: a new period is drawn uniformly in [min, max] for **every** repetition, and the press lasts half of it. The UI ensures min ≤ max and min ≥ 40 ms.
- Releasing (Turbo) or pressing again (Toggle-turbo) stops the repeat immediately. Anything still held by it is released.
- Behaviours apply to digital inputs only (keys, buttons, d-pad directions, triggers acting as buttons).
- **Behaviours allowed per action:**

  | Action | Normal | Toggle | Turbo | Toggle-turbo |
  |---|---|---|---|---|
  | Key / shortcut, mouse button, gamepad button | ✅ | ✅ | ✅ | ✅ |
  | *Default* (pass-through) | ✅ | ✅ | ✅ | ✅ |
  | Wheel (a button sends scrolling) | ✅ one notch per press | ❌ | ✅ scrolls at the interval while held | ✅ scrolls until pressed again |
  | Macro | ✅ play once | ❌ (same as Toggle-turbo) | ✅ loop while held | ✅ loop until pressed again |
  | DPI change, Profile switch | ✅ | ❌ | ❌ | ❌ |
  | Disabled | — | — | — | — |

  - *Set DPI stage*, *Next / previous DPI stage* and *Profile switch* fire on press. *Hold for DPI X* is active while held.
  - **Hold for DPI X:** on release, the DPI goes back to the value active at the press. A profile or preset switch while it's held ends the hold, and the new preset's DPI applies.
- **Editor rules:** the editor only offers the behaviours valid for the chosen action, and hides the behaviour section when only Normal applies. Switching to an action that doesn't support the current behaviour sets it to Normal; switching back restores it ("remember previous settings", GUI-only rules).
- **Wheel steps** can be remapped too, but can't be held, so they only support Normal. A wheel step mapped to a key or button sends a tap.
- **Tap duration:** anything sent as a quick press-and-release (a wheel step mapped to a key, a macro's *key tap* or *click* created by hand) is held for **30 ms**. A recorded tap or click keeps its measured hold time, and every tap/click step's hold time is editable.
- **High-resolution wheel:** mice like the Naga report each wheel movement twice, as `REL_WHEEL` and `REL_WHEEL_HI_RES` (120 units per notch), and the desktop uses the hi-res one. When a wheel direction is remapped, both are suppressed together; on pass-through both are forwarded. A *Wheel* action sends both (1 notch and 120 units).

**Macros.**
- *Normal* (play once): the macro plays to the end even if the button is released. A press while it's still playing is ignored.
- *Turbo* / *Toggle-turbo*: the macro loops, with the button's interval used as the **pause between loops** (UI label "Pause between loops").
- **Stopping** a macro (release, second press, profile switch, pause, emergency stop) cancels it at once and releases every key and button it pressed.
- **End of run:** anything a macro still holds when a run ends normally is released too (e.g. a *key down* without its *key up*).
- **Delays:** each step has a "then wait N ms" delay *after* it. *Fixed* mode uses one value for all steps. The last step's delay only matters when looping.
- **Recording** captures events as they reach the desktop: after remapping for grabbed devices, raw for the others. If a button with a turbo or a macro is pressed while recording, its emitted output is recorded as it happened (every repeat, every macro step).
- **Recorded presses become taps when possible:** a key down and its key up with no other event in between become one *key tap* step that keeps the measured hold time ("Tap A, held 80 ms"). Otherwise (e.g. Shift held while other keys are typed) they stay separate *key down* / *key up* steps. Same for mouse buttons (*click*).
- The record shortcut itself isn't recorded. Mouse movement is recorded only if the option is on; it's merged into relative moves of at least 3 px, grouping motion within ~120 ms. With "cursor position on clicks" (KDE), each click step stores the absolute position.
- **Absolute positions** are in screen-layout pixels (KDE's coordinate space covering all monitors).
- **Screen layout check:** a macro with a position outside the current layout doesn't run. A notification says why ("Macro X uses a position outside your current screens"), and the editor marks those steps.
- A macro with absolute positions **stores the screen layout it was recorded or created on** (e.g. "recorded on 3840×1080: 2 screens of 1920×1080"), and the editor shows it. A position can stay on-screen yet point at something else after a resolution change (800,1000 on 1920×1080 vs on 3840×2160). How this information is presented is tested in the mockup update (roadmap M4, step 0).

**Emergency stop and failures** (why these rules fit together: ADR 0004).
- **Holding back Backspace:** Ctrl and Alt reach the desktop normally, since nothing can tell yet that the combo is starting. When Backspace is pressed on a grabbed keyboard while Ctrl and Alt are held, it is held back (not sent, no repeat). If the combo is broken before 2 s (Backspace, Ctrl or Alt released), the held-back Backspace press is sent first, then the event that broke the combo, so a normal Ctrl+Alt+Backspace still works, just late. Once the 2 s are reached the stop fires and Backspace is never sent.
- On a keyboard that isn't grabbed, the desktop sees the combo as usual. Harmless on KDE Wayland; on **X11** with the `terminate:ctrl_alt_bksp` option it would kill the X session, so the README mentions it.
- **The emergency stop doesn't depend on the engine.** It is detected where events are read, before the engine. The stop first asks the engine to clean up (release everything, restore the G910 and the DPI, destroy virtual devices). If that hasn't finished within **200 ms** (engine stuck), the service saves the paused state and exits at once: the kernel releases every grab when the process dies.
- **Watchdog:** the engine reports to systemd regularly (`WatchdogSec`). If it stops reporting (hung, not crashed), systemd kills and restarts the service, which releases the grabs.
- **Crash-loop guard:** after **3 abnormal exits** (crash or watchdog kill) within **5 minutes**, the service starts paused and shows a notification.
- **An invalid configuration never grabs anything.** A preset, profile or settings file that can't be read is skipped and reported (notification and GUI); its devices stay native.

**Virtual devices** (ADR 0005).
- **One virtual device per physical device the service emits for** (a device with a grabbed node, or one whose vendor inputs are in use, e.g. G910 G-keys), with a stable name and ids, e.g. "Razer Naga Trinity (Input Configurator)". KDE stores pointer settings (speed, acceleration…) per device, so the user sets the virtual device's settings once and KDE remembers them, separately for each mouse. The exact naming and ids are fixed in roadmap item T.
- Keyboard LEDs (Caps / Num / Scroll Lock) that the desktop sets on a virtual keyboard are forwarded to the real keyboard behind it.
- Each controller has its own virtual pad (see Controllers).
- **Macro mouse movement** goes through one dedicated virtual pointer, "Input Configurator macros". The setup text suggests setting it to flat acceleration once in KDE's mouse settings, so relative moves stay predictable.
- **Device status in the GUI** must reflect exactly what is happening:
  - **Remapped:** the service interferes with the device in some way: it grabs at least one of its nodes, or has changed its state (G910 G-key software mode, DPI). This holds even if no key is actually changed, e.g. a co-op pad grabbed only so that all pads of its model are virtualised.
  - **Native:** the service doesn't interfere with the device at all. It may still *read* it without affecting it (emergency stop, press to find).
  - **Paused:** remapping is paused; every device behaves natively.
- Later (after v1): copy the real device's KDE pointer settings to its virtual device automatically.

**Keys and keyboard layout.**
- Key actions store **evdev key codes**, i.e. physical key positions (e.g. `KEY_Q`), not characters.
- The GUI displays labels in the user's current XKB layout. On an AZERTY layout, `KEY_Q` is shown as "A".
- Key capture records the evdev code of the physical key pressed.
- **While a key field is listening, the service grabs every keyboard**, so that keys the desktop would otherwise take first (Meta, Meta+…, Alt+Tab, Alt+F4, Print, media keys, Ctrl+Alt+F1–F7, custom KDE shortcuts…) can be captured and never reach the desktop. The grab ends on capture, on Cancel (with the mouse), when the GUI disconnects, and after a hard timeout of 10 s. The emergency stop keeps working during capture.
- A shortcut action presses its modifiers in order, then the key; releases the key, then the modifiers in reverse order. Each press and release goes in its own input report, **5 ms** apart, so the modifier is always seen before the key.

**Controllers (v1 scope).**
- **Configurable** (full action and behaviour model):
  - A, B, X, Y, View, Menu, Xbox;
  - the 4 d-pad directions;
  - bumpers LB / RB;
  - stick clicks L3 / R3;
  - triggers LT / RT.
- **Triggers are analog** (0–1023 on the author's pad), so they become buttons:
  - A trigger counts as **pressed** above a press point (default 50% of travel, adjustable per trigger with a slider in the button editor, limited to **10–90%**). It counts as released below the press point minus 5%, so it doesn't flicker.
  - When a trigger's action is *Default* with *Normal* behaviour, its analog value passes through unchanged. With *Default* and any other behaviour, the trigger is sent as a button: fully pressed or fully released, switching at its press point.
  - When it has any other action, its analog value is **not** sent to the virtual pad: the trigger only fires its action.
- **Not configurable in v1:** stick movement (the X/Y axes) **passes through unchanged**.
- The virtual pad is an "Xbox 360 pad" (`045e:028e`) copying the real pad's buttons and axis ranges.
- **Several identical controllers (couch co-op) are supported in v1.** Each real pad gets its own virtual pad and its own preset in the profile.
  - The GUI must tell them apart: pressing a button on a pad selects that pad (press to find), an *Identify* button rumbles it, and the user can rename each pad (e.g. "Guest pad").
  - **A pad is recognised by VID:PID + `uniq` (its serial).** Verified on the reference xone pad (2026-11-22): its `uniq` is a real per-unit value, unchanged after a power cycle and after moving the adapter to another USB port. `phys` (`gip0.0`) identifies the adapter slot, not the pad, so it is never used for identity. **Two identical pads are supported in theory but untested** (the author has no second identical pad): that their serials differ is assumed, not verified, and may vary between controller brands.
  - Device identity in general follows §4.2 (recognising a physical device).
  - A pad never seen before starts with **No preset**. Giving it the same preset as another pad: *Convert to…* (same model, §5.1 Profiles) or export / import.
  - **One pad virtualised ⇒ all pads of that model virtualised:** as soon as one pad gets a virtual pad, every connected pad with the same VID:PID is grabbed and gets its own virtual pad (pure pass-through if it has No preset). Reason: **player order**. A Native pad exists from the moment it connects, while a virtual pad is created later, so games could number a friend's Native pad before the remapped one. With every pad of the model virtualised, all virtual pads are created in connection order (see Player order). Such a pad shows **Remapped**, since the service does grab it.
  - **Player order:** virtual pads are created in the order the real pads connect (at service start, in discovery order). Games number players in that order.
- A virtual pad exists while the active profile maps its real pad (a preset other than No preset, or the co-op rule above), or while any active preset uses a *Controller* action. A keyboard or mouse button can drive a virtual pad even without a real controller.
- **A virtual pad survives its real pad disconnecting** (xone pads switch off when idle). It stays, silent, and the real pad is attached to it again when it reconnects, so games keep the same controller and player number. It is destroyed only when the profile no longer needs it, on pause, and on emergency stop.
- Later: stick movement remapping, deadzones and sensitivity, and keys mapped to stick movement (**not in v1**: a key can't move a stick).
- **Rumble** sent by a game to the virtual pad is forwarded to the real pad.

**Ghost controller (v1 handling, see §4.3 and ADR 0001).**
- **While a pad has a virtual pad, the root helper (§6.3) hides the real pad from every program**, games or not. Programs that already had it open drop it. Games only see the virtual pad.
- **Whenever the virtual pad goes away, the real pad is un-hidden at once:** pause, emergency stop, pad back to Native, a profile that no longer needs it, service crash or exit. Games then see the real pad appear as a newly connected controller.
- A virtual pad that survives its real pad sleeping (see Controllers) keeps the real pad hidden; the helper opens it for the service when it reconnects.
- **If the user declined the helper** at install: controllers are still remapped, the ghost pad stays visible, and the controller view explains it and offers to install the helper. Keyboards and mice are unaffected.

**Naga side panels.**
- A Naga preset stores mappings **per panel** (12-button, 7-button), independently.
- The active panel comes from the hidraw swap report, accepted once the same value has held for 1 s.
- At service start, the last known panel is assumed. It's corrected if a key above 7 arrives (⇒ 12-button panel).
- The 2-button panel is shown as "not supported yet".

**Profiles and state.**
- The service restores the **last active profile** at start.
- *Next / previous profile* follows the profile list order shown in the UI (custom or A–Z), wrapping around.
- **Temporary device preset:** a button with *Profile → this device's preset* only overrides that device's preset in the running session. The profile file is not changed. The override ends when a profile is selected (including re-selecting the current one) and when the service restarts. The GUI shows it as temporary, e.g. "Action games (temporary; the profile uses Default)". Choosing a preset from the GUI's Preset menu changes the profile, as before. A *cycle* action goes to the next preset of its own list (picked and ordered in the button editor), wrapping around; if the current preset isn't in the list, it goes to the first one.
- Switching profile or preset stops running macros and repeats first.
- **Deleting** follows one pattern: blocked while in use, with a one-click way to unbind first (same as macros, §5.1 Macros).
  - **A preset used by profiles:** the dialog lists those profiles and offers **Switch them to No preset and delete**. If the preset was active, its device goes back to Native at once. The preset is also removed from every *cycle* list; a list left empty is flagged by the "no way back" warning.
  - **A profile:** its presets are kept. The last remaining profile can't be deleted. If it's the active profile, the service switches to the next one in list order. If buttons have a *Profile → X* action pointing at it, deletion is blocked, with **Unbind from all buttons and delete** (those buttons go back to *Default*, *Normal*).
- **First run:** one profile named **"Default"**, with every device on No preset. Everything is Native and nothing is grabbed until the user changes something: installing the app never changes how devices behave by itself.
- Hotplug: a device that appears gets its preset from the active profile at once. A device that disappears is released (a controller's virtual pad stays, see Controllers).
- **Suspend, resume, user switching:** before suspend, everything held is released (no stuck keys on resume). After resume, or when the session becomes active again (back from another user or a text console, where logind removes device access), every device is treated as newly connected: grabbed again, G-keys unlocked again, DPI re-applied, pads hidden again. While the session is inactive, the service waits quietly, without errors.
- **Pause remapping** ungrabs everything, restores G910 hardware mode, un-hides real controllers and destroys the virtual devices: games then see the real controller.
- **The paused state is saved**, whether it comes from *Pause remapping* or from the emergency stop: after a service restart, logout or reboot, the service starts paused until the user resumes. The tray icon shows the paused state clearly, so the tray is where the user checks the current status.

**GUI-only rules.** "Remember previous settings when switching *What it does*" and "don't ask again for this shared preset" last for the GUI session only and are never saved.

### 5.3 Later / maybe

- Onboard memory profiles (Naga Trinity): needs reverse-engineering of Synapse's USB protocol; would only support a subset of features (no toggle-turbo, limited macros). Use cases: use without the software (other PCs, anti-cheat).
- Per-app profiles (KDE first).
- Tap-vs-hold, double-tap, layers.
- Text macros.
- Naga 2-button side panel (its buttons need the Razer protocol).
- Asking the Naga which side panel is attached at startup (needs the Razer protocol).
- Keys mapped to stick movement (e.g. WASD → left stick).

### 5.4 Out of scope

- Lighting / RGB (use OpenRGB).
- Cloud sync, accounts, telemetry, news feeds.
- Windows / macOS (v1).

## 6. Architecture

### 6.1 Components

```
┌─────────────────────┐   IPC (local socket)   ┌─────────────────────────────┐
│  GUI (config app)   │ ◄────────────────────► │  Service (daemon)           │
│  runs on demand     │                         │  always running, tiny       │
└─────────────────────┘                         │  evdev in → engine → uinput │
                                                │  device modules (G910, DPI) │
                                                └─────────────────────────────┘
```

- **Service:** Rust, minimal footprint (targets: < 10 MB RAM, ~0 % CPU idle, < 1 ms added latency). Owns devices, applies the active profile, runs macros.
- **GUI:** runs only while configuring. Its footprint matters less than its UX.
- **Profiles stored** as human-readable files (e.g. TOML) under `~/.config/…`: easy to back up and share with friends. Users never *need* to edit them.

### 6.2 Remapping engine

**A custom engine** built on the `evdev` crate, for keyboards, mice and controllers (ADR 0006).
- The GUI needs its own evdev access for "press to find" whatever the engine.
- **The engine core is testable without devices:** a pure state machine, events in → events out with timestamps. Most behaviour (turbo, toggle, macros, profile switching) is covered by unit tests.
- A normal user can create uinput devices but **can't read them back** (`spikes/README.md`), so tests use an injectable output sink rather than a loopback.

### 6.3 Permissions and installation

**A user service with udev rules (ADR 0008), plus one small root helper** that only hides remapped controllers (below and ADR 0001). Everything else runs as the user. Verified: with uaccess rules, the user can access the Naga/G910 evdev and hidraw nodes and `/dev/uinput`. Virtual controllers get user access automatically (joystick uaccess rule). The app must install its own udev rule on distros that don't ship one.

**Installation** (Fedora and Bazzite first; SteamOS nice to have):
- A release is **one download containing two binaries**:
  - the GUI: pure Rust, no WebKit (§6.4);
  - the service: a **fully static** (musl) binary with no GUI dependency, so it runs on any distro.
- **First run** (the downloaded GUI), with no root needed for these steps:
  1. Copy both binaries to `~/.local/share/input-configurator/bin/`. The downloaded file can then be deleted.
  2. Write a menu entry (`~/.local/share/applications/`, plus icon) pointing at the installed GUI, so the app is in the menu and the tray's *Open* always finds the GUI.
  3. Write a systemd **user** unit to `~/.config/systemd/user/input-configurator.service`.
  4. Run `systemctl --user enable --now` on it. "Start remapping when I log in" (Settings, default on) later enables or disables the unit.
  - Later launches: if the service isn't running, the GUI starts it (`systemctl --user start`).
  - Running a downloaded copy when a version is already installed offers to update (if newer) or opens the installed one.
  - `$HOME` is writable on every immutable distro, so no rpm-ostree layering is needed.
  - The service starts with the graphical session, which matches uaccess: device ACLs are only granted to the active local session anyway.
- **Root step**, done once with a single `pkexec` prompt: the udev rule and the controller helper.
- **udev rule:**
  - A rule in `/etc/udev/rules.d/70-input-configurator.rules` gives `TAG+="uaccess"` to `/dev/uinput`, every input event node with `ID_INPUT_KEYBOARD`, `ID_INPUT_MOUSE` or `ID_INPUT_JOYSTICK` (generic devices and the emergency stop need all keyboards), and the hidraw nodes of supported vendor devices (Razer `1532:*`, Logitech `046d:*`).
  - `/etc` is writable on Fedora Atomic / Bazzite and persists across updates. SteamOS: to verify.
  - The setup first checks whether access already works (Nobara and Bazzite ship similar rules) and skips the step if so.
  - Security trade-off: same exposure as being in the `input` group. That's acceptable for this audience and stated in the setup dialog.
- **Controller helper (root)**, ADR 0001:
  - **Exact scope:** hide a remapped controller's nodes (udev rules in `/run/udev/rules.d/`, mode `0000`, no `uaccess`, node re-created so existing openers drop it); open them as root and hand the open file to the user service; restore them on request, when the service's connection drops, when the helper stops and when it starts (leftovers from a crash).
  - **Never:** reads input events, writes to devices, touches keyboards or mice (joystick nodes only, never our own virtual devices), stores anything outside `/run`, uses the network, or accepts requests from anyone but the active session's user.
  - Root-owned binary in `/usr/local/libexec/input-configurator/`, socket-activated systemd **system** unit in `/etc/systemd/system/`. Bazzite: `/usr/local` and `/etc` are writable and persistent; to verify in M5.
  - The setup dialog and the README explain why root is needed and list this scope in plain words.
- **Updates: one-click, in the app.**
  - The GUI checks GitHub Releases when it starts, and on demand from Settings. The service doesn't poll.
  - When a newer version exists, the GUI shows it with its release notes and an **Update** button.
  - *Update* downloads the release, **verifies its signature** (minisign; the public key is built into the app), replaces both binaries, restarts the user service and relaunches the GUI. If anything fails, nothing is replaced.
  - Root is needed only if the new version changes the udev rule or the helper (one `pkexec` prompt).
  - GUI and service check each other's version over IPC; on a mismatch the GUI offers to finish the update instead of misbehaving.
- **Uninstall** (Settings): stop and remove the user unit and the binary copy; remove the udev rule and the helper (pkexec). Configuration is kept unless the user asks.
- **Coexistence with InputPlumber:** Bazzite enables InputPlumber, which may already grab controllers. The service detects `inputplumber.service` being active and tells the user, in the controller view, to disable it or leave that controller alone. It never fights for the device.
- SELinux (Fedora-based): a user service run from `$HOME` should be allowed. To verify in M5.

Note: Xbox One pads over **USB** (`xpad`) or the **Xbox Wireless Adapter** (`xone`, verified) create no `hidraw` node. The "game reads around the grab" problem mainly concerns **Bluetooth** and 8BitDo DInput mode.

### 6.4 GUI toolkit

**A pure-Rust toolkit (no WebKit)** (ADR 0002): the GUI is a self-installed binary that must run on Fedora and Bazzite without extra system packages. The UI is rebuilt from the mockups; what must be kept is their feel and UX, not their HTML.
- Candidates: **iced** (MIT; the author's slight preference) and **Slint** (its royalty-free licence requires a visible "Made with Slint" credit; check current terms).
- Chosen by the comparison spike, roadmap item T0, then recorded as ADR T1.

### 6.5 Data model (conceptual)

Files are TOML (ADR 0007); the exact schema is fixed in roadmap item T4. Concepts:

- **Device definition** (shipped with the app, data not code, one file per supported model):
  - VID:PID;
  - USB interface → node role (e.g. Naga: interface 0 = `main`, interface 2 = `side`; G910: interface 0 = `keys`, hidraw interface 1 = `hidpp`);
  - the list of inputs, each with an id, display name, default behaviour, and position on the SVG drawing;
  - variants (Naga side panels);
  - which device module to load, if any (`logitech_g_keys`, `razer_naga_trinity`).
  - Unknown devices get a generic definition built from their evdev capabilities.
- **Input id** = `<role>/<code>`, e.g. `side/KEY_1`, `main/BTN_SIDE`, `hidpp/G1`, `hidpp/MR`, `pad/BTN_SOUTH`. Panel variants prefix the role (`side12/KEY_1`, `side7/KEY_1`).
- **Preset:**
  - id, name, device (VID:PID);
  - mappings: input id → {action, behaviour, interval};
  - device settings (DPI stages);
  - `locked` for the built-in No preset and No preset (except Global buttons), which are never written to disk.
- **Profile:** id, name, and device → preset id (or `none`, or `none-except-global-buttons`).
- **Device settings** (per physical device): its identity (VID:PID plus whatever recognises it, §5.2 Controllers), the user's name for it, and its Global buttons (input id → {action, behaviour, interval}).
- **Macro:** id, name, "allow unsafe" flag, delay mode, fixed delay, steps (type, value, hold time for taps/clicks, delay after), and the screen layout it was recorded or created on (if it has absolute positions).
- **Settings:**
  - last active profile, profile list order and sort mode;
  - quick-record shortcut and its options;
  - "Start remapping when I log in" (default on; it enables or disables the systemd user unit, §6.3);
  - tray icon option;
  - paused or not (§5.2 Profiles and state);
  - the last known Naga panel.
- **Storage:** TOML files under `~/.config/input-configurator/` (one per preset, profile, macro and physical device, plus `settings.toml`).
  - Export: a single `.icx` file, which is a TOML document bundling the chosen items.
  - Ids are stable UUIDs, so renames don't break references.
- **Ownership:** the service owns and writes these files; the GUI changes them only through IPC.
- **Hand edits and live reload:** users never *need* to edit the files, but they may.
  - The service watches `~/.config/input-configurator/` (except `backups/`) and reloads a changed file about 200 ms after its last change (editors save through temporary files). Connected GUIs are notified and refresh.
  - **A broken file during a session:** the service keeps using the last good version and reports the error (notification and a marker in the GUI). At startup there is no good version yet, so the file is skipped and its devices stay Native (§5.2 Emergency stop and failures).
  - **Safe writes:** the service writes atomically (temporary file, then rename) and ignores the change events caused by its own writes.
  - When the service rewrites a hand-edited file, it keeps comments and formatting where possible (e.g. `toml_edit`; roadmap T4).
  - Simultaneous edits of the same item (by hand and from the GUI): the last write wins; no locking.

## 7. UX principles

1. **Start from the device, not from a list:** the main screen is a drawing of the device, and you click a button on it.
2. **Press to find:** pressing a physical button highlights it in the UI and opens its settings.
3. **Plain language:** "Toggle", "Repeat while held", not "EV_KEY 0x110".
4. **Button changes apply instantly**, with undo. Exception: macros are edited as a draft, with explicit Save / Undo.
5. **Switching "what it does" never loses work:** going from *Key (Ctrl+F)* to *Macro* and back to *Key* restores *Ctrl+F*. The same goes for the behaviour, e.g. a macro's "Loop until pressed again". This memory lives for the session and isn't saved to disk.
6. **Listening states are unmistakable:** while a key field is capturing, it turns red with a blinking red dot (no text, so nothing overlaps). It shows held modifiers live ("Ctrl + Shift + …") and has a Cancel button. The device's "press to select" indicator also switches off visibly.
7. **Pause remapping** (tray / title bar): all devices go back to hardware defaults until resumed. This is separate from the emergency stop.
8. **Safe by default:** the emergency combo is always shown in the UI. No confirmation is asked for mappings that disable keys: the emergency stop works on physical keys whatever the mapping, and No preset is one click away.
9. **Nothing that isn't remapping** (+DPI).
10. **Tray: owned by the service** (ADR 0003), not the GUI (StatusNotifierItem over the D-Bus session bus, no GUI libraries). It is available whenever the service runs, so pause / resume, profile switching and "resume after emergency stop" never need the GUI. Closing the GUI window quits the GUI; remapping keeps running. The tray's *Open* launches the GUI. Option: show or hide the tray icon. The tray's **Quit** stops the service and the GUI (if open), with no confirmation: a clean exit, so everything is released and devices are restored as on any exit. The service starts again at the next login **only if "Start remapping when I log in" is enabled** (Settings), and whenever the GUI is opened.
11. **Language:** the UI is in **English** in v1. All UI texts are kept in one place so translations can be added after v1 without code changes.
12. **Opening the GUI starts the service** if it isn't running (e.g. after *Quit*), so the app never shows a GUI with nothing behind it.
