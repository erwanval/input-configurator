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
| Bazzite / SteamOS **Game Mode** (gamescope session) | ⚠️ not a target: configure in Desktop mode. The service is expected to keep applying the last active profile (unverified, ROADMAP M5), but there is no tray, no desktop notifications and no absolute mouse positions in macros (no KWin). The README says so. | |
| Windows / macOS | ❌ | Core logic kept platform-agnostic, but **no promise** |

## 4. Hardware support

### 4.1 Tiers

1. **Reference devices (must work perfectly):** Razer Naga Trinity, Logitech G910, Xbox One controller.
2. **Planned devices:** 8BitDo Ultimate 2 Wireless, Steam Controller (newer model).
3. **Everything else:** works through the generic path (§4.2) without dedicated code. This includes generic MMO mice (e.g. 12 side buttons): their side buttons send ordinary keys or mouse buttons, so they work as far as the generic path allows, with a generic drawing.

### 4.2 Generic vs device-specific

- **Generic path (all devices):** Linux evdev input → remapping → uinput virtual output. Covers the vast majority of devices with zero device-specific code.
- **Per-device grab:** a mapping applies only to the device it was made for.
- **Recognising a physical device** (so it gets its presets and Global buttons back):
  1. By **VID:PID + serial (`uniq`)** when the serial is usable: non-empty, not all zeros, not marked unreliable for that model in its device definition (the Naga Trinity's `00000000001A` looks fixed in firmware), and not shared by two connected devices of the same model.
  2. Otherwise by **model alone** when only one device of that model is known: it keeps its settings whatever USB port it's plugged into.
  3. Only for two identical devices without a usable serial: by **USB port path** (e.g. `usb-0000:00:14.0-3.1.1`). Swapping their ports swaps their settings; the device's tooltip says so.
  - The USB port path is always recorded, even when it isn't used for identity. When a second device appears for a model that was recognised by model alone, the one **already connected** keeps the settings; the newcomer starts as a new device (No preset). If both appear at once (e.g. at service start), the one on the last recorded port keeps them; if neither is on it, the first in discovery order does.
  - `phys` suffixes like `gip0.0` (xone adapter slots) are never used for identity. Each of its evdev nodes is identified by its **USB interface number** (the `/inputN` suffix of `phys`), **never by node name** (see the Naga note in §4.3). Remapping the Naga's side button `1` never affects the keyboard's `1`.
  - **A different connection is a different device:** the same controller or mouse over a cable, a dongle or Bluetooth often reports a different VID:PID and uses another driver. The app treats each as a separate device, with its own presets and Global buttons. The device's tooltip says so and points to *Convert to…* (§5.1 Profiles) to copy a preset across.
    - A device with a usable serial is never matched to one without, even with the same VID:PID: they are treated as different devices. Possible case: the Xbox pad over the adapter and over a USB cable (unverified, ROADMAP M2).
- **Device-specific modules** only when unavoidable:
  - *Unlock* hidden inputs (G910: G-keys emit F1–F9 until switched to software mode via a vendor command).
  - *Hardware features* (DPI on the Naga).
- **Device visuals are data, not code:** one description file (button IDs ↔ positions) + one SVG drawing per device. Our own drawings, **no vendor images** (copyright).
- **Fallback for unknown devices:** a generic layout (generic mouse / keyboard / gamepad) + **"press the button you want to change"** detection, which works for every device.
- **Which devices are listed:** physical devices with at least one keyboard, mouse or joystick node (as udev classifies them). A device's other nodes (e.g. the G910's media keys) are grouped under it. Virtual devices of other programs (Steam, InputPlumber…) and nodes such as the power button, the lid switch or audio jacks are hidden; a *Show all devices* option shows them. Laptop touchpads are out of scope (§5.4).
- **Known devices that aren't connected** (e.g. a controller that switched off when idle) stay in the list, greyed and marked "not connected", and can still be edited.
  - **Forget this device** (on a device that isn't connected) deletes its device settings (name, Global buttons, DPI stages, side panel) and its entries in profiles; presets are kept, since they belong to the model. Once only one device of a model is known again, it is recognised by model alone. It can be undone like any change (§5.2 Undo and redo).

### 4.3 Known device notes

| Device | Notes | Risk |
|---|---|---|
| Naga Trinity | **Verified** (see `spikes/README.md`):<br>• Side panel = USB interface 2, keys `1`…`=`. Match by VID:PID + interface; the node *named* "Keyboard" is not it.<br>• Panel swaps are reported on hidraw interface 1 (`05 0e <00/01/02/03>`). They need debouncing, and the panel isn't reported at startup.<br>• 7-button panel = keys 1–7.<br>• The 2-button panel's buttons emit nothing (later, Razer protocol).<br>• DPI via Razer protocol: **not yet tested**. | Low |
| G910 | **Verified:** HID++ 2.0 on hidraw interface 1.<br>• GKEY feature (0x8010) fn 2 `01` unlocks G1–G9; they then report as HID++ notifications.<br>• M1–M3 (0x8020) and MR (0x8030) report there without any unlock. | Low |
| Xbox One controller | Author connects through the **Xbox Wireless Adapter** (`045e:02fe`) with the `xone` driver (GIP protocol, not HID): **no `hidraw` node**, so games can't read around our grab. **Verified in Ember Knights (Proton):** virtual "Xbox 360 pad" with pass-through + turbo / toggle-repeat works. The grabbed real pad is still *listed* (silent) next to the virtual one ("ghost"); harmless when players join by pressing a button. **v1 decision:** a small root helper hides the real pad while it's remapped, so no game sees the ghost (`docs/adr/0001-root-helper-for-controller-hiding.md`, §6.3). Steam Input must be off for that game. Rumble forwarding: not verified yet (ROADMAP M2). | Medium |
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
  - **Next / previous DPI stage** (wraps around);
  - **Hold for DPI stage X** ("sniper" button): stage X while the button is held, back to the previous DPI on release.
- Profile switch: whole profile (a fixed profile X, next / previous in list order, or **cycle** through a list of profiles picked and ordered in the button editor) or only this device's preset: a fixed preset X, or **cycle** through a list of this device's presets picked and ordered in the button editor. Works from any button: G910 M1–M3 or G1–G9, mouse 5, controller button… A device-preset switch from a button is **temporary** (§5.2 Profiles and state).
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
- **Recorder:** press Record, perform the actions, press Stop. New steps are inserted after the selected step, or at the end. A checkbox next to Record, **"Ignore input while this window has focus"** (checked by default), lets the user press Record, switch to the game, then come back and press Stop without recording those steps (§5.2 Macros).
- **Quick-record shortcut** (Settings): configurable as a key combination or any device button (default suggestion: G910 `MR`). When it's a single device button, the drawing marks that button "Quick record (set in Settings)", read-only; a key combination gets no marker. Works anywhere, including in games, but not while remapping is paused. The first press starts recording; the next press stops it and saves a "Quick recording N" macro, assigned to no button (the user assigns it later in the GUI). The tray's *Record macro* does the same. Optional desktop notification.
- **Recording limits** (GUI recorder and quick record alike):
  - Only one recording runs at a time. While one runs, starting another is ignored: the tray's *Record macro* becomes *Stop recording*, and the GUI's Record button is disabled during a quick recording.
  - The tray icon shows a recording state while any recording runs (§7.10): it captures keystrokes wherever they are typed.
  - Pause and the emergency stop end a recording and keep what was captured (a quick recording is saved; the GUI recorder's steps stay in the draft), with a notification. A profile or preset switch doesn't affect it.
  - A recording stops by itself after **10 minutes**, keeping what was captured, with a notification.
- **Deleting a macro** is blocked while at least one button uses it. The delete dialog lists those buttons ("Used by") and offers **Unbind from all buttons and delete**. Unbinding resets each of those buttons to its *Default* action (and *Normal* behaviour).
- **Editor:** a timeline plus a list of steps. Select a step to edit its type and value inline. Steps can be moved up/down, duplicated or deleted.
  - **Down/up pairs are visibly linked:** the editor makes it obvious which *key up* belongs to which *key down* (same for mouse buttons), e.g. by highlighting the pair when one of them is selected. Exact design in the mockup update (roadmap M4, step 0).
  - **Multi-select:** click selects one step, Ctrl+click adds or removes one, Shift+click selects a range, Ctrl+A selects all. On the timeline, holding the left button and dragging draws a box; the steps inside it are selected on release.
  - On a selection: **delete, duplicate** (copies go right after the last selected step, same order), **move up/down**, **copy / paste** (also into another macro). With several steps selected, the inline editor shows only the shared fields: the "then wait" delay and, for taps and clicks, the hold time. Each operation is one undo step.
  - **Complete pairs by default:** selecting one half of a down/up pair for delete, duplicate, copy or cut includes its partner automatically (shown with the pair highlight). A move that would put a *key up* before its *key down* is blocked.
  - **"Allow unsafe macro"**, a checkbox **per macro** in its editor: turns off the automatic pair completion and allows a *key up* before its *key down*, so incomplete pairs can exist. Incomplete pairs are highlighted (colour or a small warning icon; style decided in the mockup update), a tooltip explains the risk (a key stays held until the macro ends), and the Macros list marks unsafe macros. The end-of-run release (§5.2 Macros) **still applies**: an unsafe macro never leaves a key held after it ends.
- **Preview** (▶ in the editor) walks through the steps on screen, highlighting each one for its delay. It sends nothing: a macro is tested for real by assigning it to a button.
- **Step types:** key down/up, key tap (with its hold time), mouse button down/up/click (with its hold time), controller button down/up/press (with its hold time; LT / RT as buttons, no stick movement, as for *Controller* actions), wheel, delay, mouse move.
  - Controller steps go to the same virtual pad as *Controller* actions on a keyboard or mouse ("Controller 1", §5.2 Controllers). Recording captures controller buttons too.
- **Delays**, selectable per macro:
  1. *Per step* (default): each step has its own delay, recorded or set by hand, always editable;
  2. *Fixed*: the same delay after every step. Switching back to *Per step* restores the per-step delays.
  - Any delay, per step or fixed, is either an exact value or a **random range** (e.g. "then wait 50–100 ms").
- **Mouse in macros:**
  - *Relative movement* ("move 120 units right"): v1. **Approximate:** the desktop applies pointer acceleration, so units are not pixels. The UI says "units" and points to absolute moves for exact positions.
  - *Absolute position* ("move cursor to 1200,640"): v1 on KDE. **Verified:** 0 px error across both screens; reading the cursor through KWin takes about 24 ms.
- Not in v1: text-typing macros (keyboard-layout dependent), conditional/scripted macros.

> **Wayland caveat on absolute mouse position:** working at the evdev level, we only see relative mouse deltas, never where the cursor actually is, and Wayland does not let ordinary apps read the global cursor position.
> - *Playback* works: a virtual absolute-pointer device whose axis range equals the whole screen layout (KWin maps it onto all monitors). It must be recreated when the layout changes.
> - *Recording* positions needs help from the compositor. On KDE, a KWin script / D-Bus can report the cursor position, so this is KDE-specific. The service loads its KWin script over D-Bus when it starts and unloads it on exit: nothing is installed in KWin, and nothing is left behind. A fallback is a "pick position" overlay in the GUI.

#### Profiles

Two levels:
- **Preset**: the mappings of *one device* (e.g. Naga "Action games", G910 "Ember Knights").
- **Profile**: picks *one preset per device* (e.g. profile "Ember Knights" = Naga "Action games" + G910 "Ember Knights" + Xbox "Turbo A / RB").

Rules:
- A preset can be **shared** by several profiles: one mouse preset for several games, with a different keyboard preset for each. The UI shows "Shared with …" so you know an edit affects other profiles.
- **First edit of a shared preset asks first.** The dialog lists the affected profiles and offers:
  - **Make a copy for "<profile>" only** (listed first as the safest): creates "<preset> (<profile>)" with the change, used only by the current profile.
  - **Apply to all N profiles:** edits the shared preset, and won't ask again for that preset until the GUI is closed.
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
- **Names are unique:** profile names and macro names are unique, and preset names are unique per device model. Renaming to a name already in use is refused, with a message. A name that is taken gets a number: "X (copy)", "X (copy 2)"…
  - *New profile* creates "New profile" ("New profile 2", "New profile 3"… if taken), with every device on No preset (or *No preset (except Global buttons)*, see No preset above).
  - *Duplicate profile* creates "<name> (copy)", using the same presets.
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
  - Checkboxes per profile, preset (grouped by device), macro and **device settings** (a device's name, Global buttons and DPI stages), with *Check all / Uncheck all* and *All / None* per section.
  - Macros used by an exported Global button are included automatically, like those of presets.
  - On import, device settings and the device entries of profiles go to the devices the user picks (Import, *Device targets*).
  - Presets and macros needed by a checked item are included automatically, marked "needed by X".
  - Pick the destination folder (system folder picker) and the file name.
- **Import:** pick a file, then a checklist of everything it contains, with *Check all / Uncheck all*.
  - **Conflict = same id or same name.** Conflicting items get an amber marker that says which: *"Same item (from an earlier import)"* (same id, even if renamed on either side) or *"Different item with the same name"*. Per-item choice:
    - **Overwrite:** replaces the content but **keeps the existing item's id**, so everything that uses it keeps working; references inside the imported file are redirected to it.
    - **Keep both:** the imported item gets a **new id** and the name "Name (copy)" ("Name (copy 2)"… if taken).
    - **Skip** ("use mine"): references inside the imported file to the skipped item are redirected to the existing one (e.g. a friend's profile imported with *your* "FPS" preset).
  - **Dependencies** mirror export: an item needed by a checked item is checked automatically and marked "needed by X". It can be unchecked only if the same item (same id) already exists, so no imported item ever points at nothing.
  - **Device targets:** device settings, and each device entry of a profile, belong to one physical device. For each one, the import lists the compatible devices that are connected or known. The device it was exported from is checked by default; the others are unchecked. Each checked device makes one import line, e.g. a friend's Global buttons imported onto both co-op pads. A target that already has Global buttons is a conflict like any other item. The exact flow is designed in the mockup update (roadmap M4, step 0).
    - **Compatible** means the same model. A preset for another model of the same kind goes through *Convert to…* after the import.
    - When the source device isn't there (e.g. a friend's file) and exactly one compatible device is, that one is checked by default.
    - When no compatible device is known, the item is kept for that model and applies to the first device of that model that appears.
  - Bulk buttons: *Overwrite all*, *Keep both for all*, *Skip all conflicts*.
  - "Only show conflicts" filter. *Abort* leaves everything unchanged.
  - **A file from a newer version** (a newer file format) is refused: "This file was made with a newer version of Input Configurator. Update the app first."
  - **"Export a backup before import"** checkbox, **checked by default**: before anything is imported, a **full** export (every profile, preset, macro and device settings) is saved to `~/.config/input-configurator/backups/` as `before-import-<date>-<time>.icx`. Each kind of backup (before import, before restore, before update) keeps its own last **10**; older ones are deleted automatically.
- **Backups** (Settings → Backup & sharing): a list of the saved backups (date, and what created it, e.g. "before importing friends.icx"). A backup is an ordinary `.icx` file, so it can be used two ways:
  - **Restore** (from this list): replaces the **entire** configuration (profiles, presets, macros, device settings) with the backup, i.e. a true rollback, including removing items added since. A backup of the current state is saved first, so a restore can itself be undone. Switching to the restored active profile follows the usual rule (macros and repeats stopped, everything released). App settings (tray, quick-record shortcut…) are not part of backups and stay unchanged.
  - **Import** (like any `.icx`): merges chosen items into the current configuration, e.g. to get back one preset deleted last week without losing everything changed since. Items added since the backup are not removed.
  - **Before an update that changes the file format**, the service saves a full backup (`before-update-<old version>-<new version>.icx`) before migrating the files.
  - **Keyboard layout check:** the `.icx` records the exporter's keyboard layout. If it differs from the importer's and the file contains key actions, import warns and offers both:
    - **Keep the same physical keys** (best for games: WASD stays WASD, but an AZERTY Ctrl+Z becomes Ctrl+W on QWERTY);
    - **Keep the same characters** (best for shortcuts: Ctrl+Z stays Ctrl+Z, but key positions move).
- File format: a single `.icx` file, which is a TOML document (see §6.5).
- Per-application automatic switching: **later**.

#### DPI

- Set DPI stages for supported mice (Naga Trinity first). **The stages belong to the physical mouse** (its device settings, like Global buttons), so DPI actions work the same in every preset, Global buttons included. A mouse has between **1 and 10** stages, set by the user.
- A stage is **one DPI value**, used for both axes in v1 (separate X / Y values: later). The allowed range and step come from the device definition; the Naga Trinity's are checked in the DPI spike (ROADMAP M2).
- A mouse seen for the first time has **one stage**, set to the DPI read from it when it connects.
- A DPI action or starting stage that points at a stage the mouse no longer has uses its last stage.
- Each preset can pick a **starting stage**, applied when the preset becomes active. The default is **Mouse's own DPI**: the DPI read from the mouse when it connected, as with *No preset*.
- A stage changed by a button lasts until the next preset switch and isn't saved.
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

**Default action.** *Default* means "what this input does with No preset" (the device's own behaviour). A preset with no changes sends the same output as No preset, but the device may still show **Remapped**, because the service changes its state (e.g. G910 G-keys unlocked, below).
- G910 G1–G9: with No preset the G-keys are **not unlocked**, so they type F1–F9 (hardware). With *No preset (except Global buttons)* they're unlocked only if a Global button is on a G-key. In any other preset the service unlocks them, and *Default* for G1–G9 means "emit F1–F9", so unchanged keys keep working. M1–M3 and MR send nothing on their own, so their *Default* is "nothing". (The mockup's "Default: Nothing" for G-keys is wrong.)
  - **Press to find on a G-key under No preset:** G1–G9 then send F1–F9. Whether the service can tell them from the real F1–F9 keys (different `MSC_SCAN` values) is not verified yet (ROADMAP M2). If it can't, pressing G1 under No preset selects F1.
- Naga: the two buttons behind the wheel currently emit **mouse buttons 4/5** (BTN_SIDE / BTN_EXTRA), not DPI changes. The UI names them "Button behind wheel (front/back)", and their *Default* is what they emit. DPI change is an action the user can assign to them. (The mockup's "DPI up/down" labels are wrong.)

**Presses, releases and grabs.**
- **A release goes to whatever handled the press.** Once a physical press has started an action, its release ends that same action, even if the mapping, the preset or the profile changed in between (live edit, profile switch, cycle preset…). Example: M1 switches profile on press; its release does nothing in the new profile.
- **Outputs are reference-counted.** A virtual key or button stays pressed as long as at least one source holds it (a physical input, a toggle, a turbo, a macro). Example: two buttons mapped to Ctrl; press both, release one: Ctrl stays held. A real pad's A and a key mapped to pad A combine the same way.
- **When a source stops**, everything it held is released: device unplugged, profile or preset switch, pause, emergency stop. A device that disappears releases every output its inputs were holding.
- **Grab policy:** the service grabs an evdev node only when the active preset has at least one non-*Default* mapping on that node. Exceptions: co-op pads (Controllers) and key capture (Keys). Examples: a G910 preset that only changes G-keys grabs no evdev node (G-keys arrive over hidraw); a Naga preset that only changes side-panel keys grabs only the side-panel node, so pointer motion is untouched.
- **A node is grabbed only once none of its keys or buttons is held.** The desktop saw those presses from the real device; after a grab it would never see their releases, so the keys would stay stuck. The service waits until every key on the node is released, then grabs it. There is no timeout: while it waits, the GUI shows "Waiting for you to release <key>" on that device, and the new mappings for that node aren't active yet.
- **Keys held elsewhere combine with remapped output.** The service never releases or hides what the user holds on other inputs: Shift held on the keyboard plus a mouse button mapped to Ctrl+C gives Ctrl+Shift+C, and a macro played while the user holds a key plays with that key held. Games rely on this (Shift + a remapped key).
- **Kernel key repeat** (events with value 2) is never a press: it doesn't toggle, start a turbo or restart anything. It is dropped on grabbed nodes, since the desktop does its own key repeat, and virtual keyboards don't turn on kernel repeat.
- **The service never reads or grabs its own virtual devices.** It recognises them by their sysfs path (under `/devices/virtual/`) plus a `phys` string of its own, never by name. This matters most for virtual pads: the user can read them, and they look exactly like a real Xbox 360 pad.

**Behaviours.**
- Turbo interval = one full press+release period: 100 ms means 10 presses/s, held for 50 ms and released for 50 ms. The first press is emitted **immediately** on the physical press.
- **Minimum interval 40 ms** (25/s), so each repeat is held at least 20 ms and released at least 20 ms. Shorter presses can fall between two frames of a game running at 60 fps and be missed.
- **Shortcuts need longer:** a shortcut's minimum interval grows by **10 ms per modifier** (Ctrl+C: 50 ms), because its presses and releases are sent 5 ms apart (§5.2 Keys).
- Random interval: a new period is drawn uniformly in [min, max] for **every** repetition, and the press lasts half of it. The UI ensures min ≤ max and min ≥ 40 ms.
- Releasing (Turbo) or pressing again (Toggle-turbo) stops the repeat immediately. Anything still held by it is released.
- **Online games note:** in the button editor, the *Turbo* and *Toggle-turbo* behaviours and the *Macro* action each have a tooltip saying that turbo and macros may break the rules of online competitive games, and that some games detect them from input timing. A tooltip only: no prompt, no warning icon.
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

  - *Set DPI stage*, *Next / previous DPI stage* and *Profile switch* fire on press. *Hold for DPI stage X* is active while held.
  - **Hold for DPI stage X:** on release, the DPI goes back to the value active at the press. A profile or preset switch while it's held ends the hold, and the new preset's starting stage applies (the mouse's own DPI on No preset or when the preset has no starting stage).
- **Editor rules:** the editor only offers the behaviours valid for the chosen action, and hides the behaviour section when only Normal applies. Switching to an action that doesn't support the current behaviour sets it to Normal; switching back restores it ("remember previous settings", GUI-only rules).
- **Wheel steps** can be remapped too, but can't be held, so they only support Normal. A wheel step mapped to a key or button sends a tap.
- **Tap duration:** anything sent as a quick press-and-release (a wheel step mapped to a key, a macro's *key tap* or *click* created by hand) is held for **30 ms**. A recorded tap or click keeps its measured hold time, and every tap/click step's hold time is editable.
- **High-resolution wheel:** mice like the Naga report each wheel movement twice, as `REL_WHEEL` and `REL_WHEEL_HI_RES` (120 units per notch), and the desktop uses the hi-res one. When a wheel direction is remapped, both are suppressed together; on pass-through both are forwarded. A *Wheel* action sends both (1 notch and 120 units).
- **Partial hi-res steps:** some wheels (e.g. free-spinning ones) send less than 120 units at a time. A remapped wheel direction fires once per 120 units added up in that direction.

**Macros.**
- *Normal* (play once): the macro plays to the end even if the button is released. A press of the same button while it's still playing is ignored.
- **Several macros can run at once:** different macros, or the same macro on different buttons. Their outputs combine like any other sources (reference counting).
- *Turbo* / *Toggle-turbo*: the macro loops, with the button's interval used as the **pause between loops** (UI label "Pause between loops").
- **Stopping** a macro (release, second press, profile switch, pause, emergency stop) cancels it at once and releases every key and button it pressed.
- **End of run:** anything a macro still holds when a run ends normally is released too (e.g. a *key down* without its *key up*).
- **Delays:** each step has a "then wait N ms" delay *after* it. *Fixed* mode uses one value for all steps. The last step's delay only matters when looping. A random range is drawn uniformly in [min, max] for each step on every run, like the turbo's random interval; the editor ensures min ≤ max.
- **Recording** captures events as they reach the desktop: after remapping for grabbed devices, raw for the others. If a button with a turbo or a macro is pressed while recording, its emitted output is recorded as it happened (every repeat, every macro step).
- **Recorded presses become taps when possible:** a key down and its key up with no other event in between become one *key tap* step that keeps the measured hold time ("Tap A, held 80 ms"). Otherwise (e.g. Shift held while other keys are typed) they stay separate *key down* / *key up* steps. Same for mouse buttons (*click*).
- **What the recorder ignores:** with **"Ignore input while this window has focus"** checked, events are recorded only while the GUI window doesn't have focus. In every case, releases at the start whose press wasn't recorded are dropped, and so is the click that pressed *Stop*.
- The record shortcut itself isn't recorded. Mouse movement is recorded only if the option is on; it's merged into relative moves of at least 3 px, grouping motion within ~120 ms. With "cursor position on clicks" (KDE), each click step stores the absolute position.
- **Absolute positions** are in screen-layout pixels (KDE's coordinate space covering all monitors).
- **Outside KDE**, the app can't read the screen layout or the cursor position: a macro with absolute positions doesn't run, and a notification says why. The absolute step type and the "cursor position on clicks" recording option are greyed out, with a tooltip.
- **Screen layout check:** a macro with a position outside the current layout doesn't run. A notification says why ("Macro X uses a position outside your current screens"), and the editor marks those steps.
- A macro with absolute positions **stores the screen layout it was recorded or created on** (e.g. "recorded on 3840×1080: 2 screens of 1920×1080"), and the editor shows it. A position can stay on-screen yet point at something else after a resolution change (800,1000 on 1920×1080 vs on 3840×2160). How this information is presented is tested in the mockup update (roadmap M4, step 0).

**Emergency stop and failures** (why these rules fit together: ADR 0004).
- **The combo:** either Ctrl and either Alt (AltGr included) plus Backspace, all on the **same keyboard**, checked on the physical keys.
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
    - The rule is **per model**. A Native pad of another model (e.g. a friend's DualSense) is left alone, because a virtual Xbox 360 pad would lose its own features (gyro, touchpad…). It can still be numbered before the remapped pad; connecting it after avoids that.
  - **Player order:** virtual pads are created in the order the real pads connect (at service start, in discovery order). Games number players in that order.
- A virtual pad exists while the active profile maps its real pad (a preset other than No preset, or the co-op rule above), or while any active preset uses a *Controller* action. A keyboard or mouse button can drive a virtual pad even without a real controller.
  - **Such output goes to "Controller 1"**, the first virtual pad in player order, and combines with that pad's own input (reference counting). Use case: a mouse button that sends A with turbo for the player holding the pad.
  - If no real pad is virtualised but one is connected (Native), the first one in player order is virtualised (pure pass-through if it has No preset, shown **Remapped**, hidden by the helper) and its virtual pad is Controller 1. The co-op rule above then applies to its model.
  - If no real pad is connected, a virtual pad is created for this output. The first real pad that connects then takes it over (as after sleep), so it becomes player 1 instead of player 2.
  - Later (not v1): a target picker in the action, e.g. a keyboard's own virtual pad for a second player on keyboard.
- **A virtual pad survives its real pad disconnecting** (xone pads switch off when idle). It stays, silent, and the real pad is attached to it again when it reconnects, so games keep the same controller and player number. It is destroyed only when the profile no longer needs it, on pause, and on emergency stop.
- Later: stick movement remapping, deadzones and sensitivity, and keys mapped to stick movement (**not in v1**: a key can't move a stick).
- **Rumble** sent by a game to the virtual pad is forwarded to the real pad.

**Ghost controller (v1 handling, see §4.3 and ADR 0001).**
- **While a pad has a virtual pad, the root helper (§6.3) hides the real pad from every program**, games or not. Programs that already had it open drop it. Games only see the virtual pad.
- **Whenever the virtual pad goes away, the real pad is un-hidden at once:** pause, emergency stop, pad back to Native, a profile that no longer needs it, service crash or exit. Games then see the real pad appear as a newly connected controller.
- A virtual pad that survives its real pad sleeping (see Controllers) keeps the real pad hidden; the helper opens it for the service when it reconnects.
- **If the user declined the helper** (it is offered the first time a controller is given a preset, §6.3): controllers are still remapped, the ghost pad stays visible, and the controller view explains it and offers to install the helper. Keyboards and mice are unaffected.

**Naga side panels.**
- A Naga preset stores mappings **per panel** (12-button, 7-button), independently.
- **The panel in use** is the one selected in the GUI, which shows all three panels. A hidraw swap report, accepted once the same value has held for 1 s, selects the new panel automatically, and so does a key above 7 (⇒ 12-button panel).
- The selection is saved per mouse (device settings), and the service uses it at start. A panel swapped while the mouse was unplugged isn't reported: the user selects it in the GUI.
- A swap report `00` (panel removed) is ignored: the selection stays as it was.
- The GUI marks the panel in use as **"In use"** (the mockup's "detected" label is replaced).
- The 2-button panel is shown as "not supported yet".

**Profiles and state.**
- The service restores the **last active profile** at start.
- *Next / previous profile* follows the profile list order shown in the UI (custom or A–Z), wrapping around. A profile *cycle* goes to the next profile of its own list (picked and ordered in the button editor), wrapping around; if the current profile isn't in the list, it goes to the first one.
- **Temporary device preset:** a button with *Profile → this device's preset* only overrides that device's preset in the running session. The profile file is not changed. The override ends when a profile is selected (including re-selecting the current one) and when the service restarts. The GUI shows it as temporary, e.g. "Action games (temporary; the profile uses Default)". Choosing a preset from the GUI's Preset menu changes the profile, as before. A *cycle* action goes to the next preset of its own list (picked and ordered in the button editor), wrapping around; if the current preset isn't in the list, it goes to the first one.
- Switching profile or preset stops running macros and repeats first, and releases toggles, including those of Global buttons, even though their mapping stays the same.
- **Feedback without the GUI:** a profile or device-preset switch made from a button shows a desktop notification (e.g. "Profile: Ember Knights"), and so can a DPI change made from a button ("DPI 1800, stage 2"). Settings: "Notify on profile switch" (default on) and "Notify on DPI change" (default off). Fullscreen games or Do Not Disturb may hide notifications; the tray icon's tooltip always shows the active profile (§7.10).
- **Deleting** follows one pattern: blocked while in use, with a one-click way to unbind first (same as macros, §5.1 Macros).
  - **A preset used by profiles:** the dialog lists those profiles and offers **Switch them to No preset and delete**. If the preset was active, its device goes back to Native at once. The preset is also removed from every *cycle* list; a list left empty is flagged by the "no way back" warning. Buttons and Global buttons with a *this device's preset → X* action pointing at it are listed too, and go back to *Default*, *Normal*.
  - **A profile:** its presets are kept. The last remaining profile can't be deleted. If it's the active profile, the service switches to the next one in list order. If buttons have a *Profile → X* action pointing at it, deletion is blocked, with **Unbind from all buttons and delete** (those buttons go back to *Default*, *Normal*). The profile is also removed from every profile *cycle* list; a list left empty is flagged by the "no way back" warning.
- **First run:** one profile named **"Default"**, with every device on No preset. Everything is Native and nothing is grabbed until the user changes something: installing the app never changes how devices behave by itself.
- **A profile with no usable entry for a device** (a device first seen after the profile was made, an entry removed by hand, or a preset id that no longer exists) uses the *New profile* default: No preset, or *No preset (except Global buttons)* for a device with Global buttons. A missing preset id is also reported like a broken file (§6.5).
- Hotplug: a device that appears gets its preset from the active profile at once. A device that disappears is released (a controller's virtual pad stays, see Controllers).
- **Suspend, resume, user switching:** before suspend, everything held is released (no stuck keys on resume). After resume, or when the session becomes active again (back from another user or a text console, where logind removes device access), every device is treated as newly connected: grabbed again, G-keys unlocked again, DPI re-applied, pads hidden again. While the session is inactive, the service waits quietly, without errors.
- **Pause remapping** ungrabs everything, restores G910 hardware mode, un-hides real controllers and destroys the virtual devices: games then see the real controller.
- **The paused state is saved**, whether it comes from *Pause remapping* or from the emergency stop: after a service restart, logout or reboot, the service starts paused until the user resumes. The tray icon shows the paused state clearly, so the tray is where the user checks the current status. When the tray icon is hidden or the desktop has no tray (e.g. GNOME without the AppIndicator extension), starting paused shows a desktop notification.

**Undo and redo.**
- One history covers every configuration change made in the GUI: button mappings and Global buttons; creating, renaming and deleting presets, profiles and macros; saving a macro's draft; profile contents; settings. Switching the active profile is not a change. Redo is available too.
- One user action is **one step**, including everything it cascades to: undoing the deletion of a preset that switched profiles to No preset and reset buttons restores all of it.
- The history is kept by the **service**, which owns the files (§6.5), so it survives the GUI closing.
- Exceptions: macro drafts keep their own Undo / Redo (§5.1 Macros); imports and restores are undone with backups instead (§5.1 Backups).
- The **last 100** changes stay in the history after the GUI closes.
- If an item was changed outside the GUI since (hand edit, import, restore), the newest history step that touches it and **every older step** are dropped, so the remaining history can always be undone in order.

**GUI-only rules.** "Remember previous settings when switching *What it does*" and "don't ask again for this shared preset" last for the GUI session only and are never saved.

### 5.3 Later / maybe

- Onboard memory profiles (Naga Trinity): needs reverse-engineering of Synapse's USB protocol; would only support a subset of features (no toggle-turbo, limited macros). Use cases: use without the software (other PCs, anti-cheat).
- Per-app profiles (KDE first).
- Tap-vs-hold, double-tap, layers.
- Text macros.
- Naga 2-button side panel (its buttons need the Razer protocol).
- Asking the Naga which side panel is attached at startup (needs the Razer protocol).
- Keys mapped to stick movement (e.g. WASD → left stick).
- Sony pads and the built-in controllers of handheld PCs (Steam Deck, ROG Ally…): dedicated support after v1. In v1 they only get what the generic path gives, untested.
- A target picker for *Controller* actions on a keyboard or mouse (e.g. a second player on keyboard, §5.2 Controllers).
- Horizontal scrolling and wheel tilt, as inputs and as *Wheel* actions.
- Quick record and assign: the next button pressed gets the new macro.
- G910 M1–M3 LEDs showing the active preset.

### 5.4 Out of scope

- Lighting / RGB (use OpenRGB).
- Laptop touchpads.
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
- **Profiles stored** as human-readable TOML files (ADR 0007) under `~/.config/…`: easy to back up and share with friends. Users never *need* to edit them.

### 6.2 Remapping engine

**A custom engine** built on the `evdev` crate, for keyboards, mice and controllers (ADR 0006).
- "Press to find", live feedback and the Test view get their events from the service over IPC. The GUI never opens input devices: it couldn't see a grabbed device's events anyway.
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
- **Root steps** (`pkexec`), each asked only when it is needed:
  - the udev rule, at first run, only if device access doesn't already work (below);
  - the controller helper, offered in the GUI the first time a controller is given a preset. Declining keeps the offer in the controller view (§5.2 Ghost controller).
  - If both are needed at the same moment, one prompt covers both.
- **udev rule:**
  - A rule in `/etc/udev/rules.d/70-input-configurator.rules` gives `TAG+="uaccess"` to `/dev/uinput`, every input event node with `ID_INPUT_KEYBOARD`, `ID_INPUT_MOUSE` or `ID_INPUT_JOYSTICK` (generic devices and the emergency stop need all keyboards), and the hidraw nodes of supported vendor devices (Razer `1532:*`, Logitech `046d:*`).
  - `/etc` is writable on Fedora Atomic / Bazzite and persists across updates. SteamOS: to verify.
  - The setup first checks whether access already works (Nobara and Bazzite ship similar rules) and skips the step if so.
  - Security trade-off: same exposure as being in the `input` group. That's acceptable for this audience and stated in the setup dialog.
- **Controller helper (root)**, ADR 0001:
  - **Exact scope:** hide a remapped controller's nodes: its joystick event and `js` nodes, plus any hidraw node of the same HID device (udev rules in `/run/udev/rules.d/`, mode `0000`, no `uaccess`, node re-created so existing openers drop it); open them as root and hand the open file to the user service; restore them on request, when the service's connection drops, when the helper stops and when it starts (leftovers from a crash).
  - **Never:** reads input events, writes to devices, touches keyboards or mice (only joystick nodes and the hidraw nodes of the same HID device, never our own virtual devices), stores anything outside `/run`, uses the network, or accepts requests from anyone but the active session's user.
  - Root-owned binary in `/usr/local/libexec/input-configurator/`, socket-activated systemd **system** unit in `/etc/systemd/system/`. Bazzite: `/usr/local` and `/etc` are writable and persistent; to verify in M5.
  - The setup dialog and the README explain why root is needed and list this scope in plain words.
- **Updates: one-click, in the app.**
  - The GUI checks GitHub Releases when it starts (setting **"Check for updates when the app starts"**, default on), and on demand from Settings. The service doesn't poll.
  - When a newer version exists, the GUI shows it with its release notes and an **Update** button.
  - *Update* downloads the release, **verifies its signature** (minisign; the public key is built into the app), replaces both binaries, restarts the user service and relaunches the GUI. If anything fails, nothing is replaced.
  - Updating is never automatic. The update dialog says that remapping stops for a moment while the service restarts and that controllers reconnect, so it's best done outside a game.
  - Root is needed only if the new version changes the udev rule or the helper (one `pkexec` prompt).
  - **No downgrade from the app.** To roll back: uninstall (keeping the configuration), run the older release's download, then restore the `before-update-<old version>-<new version>.icx` backup from Settings (§5.1 Backups), which is in the older file format. Until then, files in a newer format than the app knows are treated as unreadable (§5.2 Emergency stop and failures).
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
  - mappings: input id → {action (with its cycle list for a profile or preset cycle), behaviour, interval (fixed or random range), trigger press point};
  - starting DPI stage (optional; none = the mouse's own DPI);
  - `locked` for the built-in No preset and No preset (except Global buttons), which are never written to disk.
- **Profile:** id, name, and physical device (its device settings id) → preset id (or `none`, or `none-except-global-buttons`).
- **Device settings** (per physical device): an id, its identity (VID:PID plus whatever recognises it, §4.2), its last USB port path, the user's name for it, its Global buttons (input id → the same fields as a preset mapping), its DPI stages, and its selected Naga side panel.
- **Macro:** id, name, "allow unsafe" flag, delay mode, fixed delay (value or range), steps (type, value, hold time for taps/clicks, delay after: value or range), and the screen layout it was recorded or created on (if it has absolute positions).
- **Settings:**
  - last active profile, profile list order and sort mode;
  - quick-record shortcut and its options;
  - "Start remapping when I log in" (default on; it enables or disables the systemd user unit, §6.3);
  - tray icon option and "Closing the window keeps remapping running in the tray" (§7.10);
  - paused or not (§5.2 Profiles and state);
  - the recorder options ("Ignore input while this window has focus", record mouse movement, cursor position on clicks);
  - *Show all devices* (§4.2);
  - "Check for updates when the app starts" (§6.3);
  - "Notify on profile switch" and "Notify on DPI change" (§5.2 Profiles and state).
- **Storage:** TOML files under `~/.config/input-configurator/` (one per preset, profile, macro and physical device, plus `settings.toml`).
  - Export: a single `.icx` file, which is a TOML document bundling the chosen items.
  - Ids are stable UUIDs, so renames don't break references.
- **Ownership:** the service owns and writes these files; the GUI changes them only through IPC.
- **Hand edits and live reload:** users never *need* to edit the files, but they may.
  - The service watches `~/.config/input-configurator/` (except `backups/`) and reloads a changed file about 200 ms after its last change (editors save through temporary files). The GUI, if open, is notified and refreshes.
  - **A broken file during a session:** the service keeps using the last good version and reports the error (notification and a marker in the GUI). At startup there is no good version yet, so the file is skipped and its devices stay Native (§5.2 Emergency stop and failures).
  - **Safe writes:** the service writes atomically (temporary file, then rename) and ignores the change events caused by its own writes.
  - When the service rewrites a hand-edited file, it keeps comments and formatting where possible (e.g. `toml_edit`; roadmap T4).
  - Simultaneous edits of the same item (by hand and from the GUI): the last write wins; no locking.

## 7. UX principles

1. **Start from the device, not from a list:** the main screen is a drawing of the device, and you click a button on it.
    - Next to the drawing, a **Changed buttons** list shows every input whose mapping differs from *Default* in the current preset, plus the Global buttons; clicking one selects it. On a device with a generic drawing, inputs that aren't drawn are reached with press to find, and this list is the main way back to them.
2. **Press to find:** pressing a physical button highlights it in the UI and opens its settings. Its action still fires as usual; the live feedback strip shows what it did.
3. **Plain language:** "Toggle", "Repeat while held", not "EV_KEY 0x110".
4. **Button changes apply instantly**, with undo. Exception: macros are edited as a draft, with explicit Save / Undo.
5. **Switching "what it does" never loses work:** going from *Key (Ctrl+F)* to *Macro* and back to *Key* restores *Ctrl+F*. The same goes for the behaviour, e.g. a macro's "Loop until pressed again". This memory lives for the session and isn't saved to disk.
6. **Listening states are unmistakable:** while a key field is capturing, it turns red with a blinking red dot (no text, so nothing overlaps). It shows held modifiers live ("Ctrl + Shift + …") and has a Cancel button. The device's "press to select" indicator also switches off visibly.
7. **Pause remapping** (tray / title bar): all devices go back to hardware defaults until resumed. This is separate from the emergency stop.
8. **Safe by default:** the emergency combo is always shown in the UI. No confirmation is asked for mappings that disable keys: the emergency stop works on physical keys whatever the mapping, and No preset is one click away.
9. **Nothing that isn't remapping** (+DPI).
10. **Tray: owned by the service** (ADR 0003), not the GUI (StatusNotifierItem over the D-Bus session bus, no GUI libraries). It is available whenever the service runs, so pause / resume, profile switching and "resume after emergency stop" never need the GUI. Tray menu: profiles, pause / resume, record macro (quick record, §5.1 Macros), open, quit. The tray's *Open* launches the GUI. Option: show or hide the tray icon.
    - **Left click** opens the menu. *More profiles…* opens the GUI on the Profiles tab.
    - **Icon states:** normal, paused, recording (a macro recording runs, §5.1 Macros) and error (a file couldn't be read, or device access is missing). The tooltip shows the active profile and the state.
    - **Closing the GUI window** follows the setting **"Closing the window keeps remapping running in the tray"** (default on). Checked: the GUI quits, the service keeps running, and remapping stays active until *Quit* in the tray menu. Unchecked: closing the window also stops the service, as *Quit* does: remapping stops and the tray icon disappears.
    - The setting applies whether the tray icon is shown or hidden. With the icon hidden and the setting checked, remapping keeps running with nothing visible: the user chose that. The mockup greys the setting out when the icon is hidden; v4 must not.
    - There is no "Start minimized in the tray": the GUI never starts by itself.
    - The tray's **Quit** stops the service and the GUI (if open), with no confirmation: a clean exit, so everything is released and devices are restored as on any exit. The service starts again at the next login **only if "Start remapping when I log in" is enabled** (Settings), and whenever the GUI is opened.
11. **Language:** the UI is in **English** in v1. All UI texts are kept in one place so translations can be added after v1 without code changes.
12. **Opening the GUI starts the service** if it isn't running (e.g. after *Quit*), so the app never shows a GUI with nothing behind it.
    - **Only one GUI runs at a time:** launching it again brings the open window to the front.
    - **When the service isn't usable** (stopped, crashed, can't start, lacks device access, or runs another version), the GUI shows a banner saying so, with *Start* (or *Finish update*, §6.3) and *Show details*. Nothing in the GUI pretends to work meanwhile.
