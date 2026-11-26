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
3. **Everything else:** works through the generic path (§4.2) without dedicated code. This includes generic MMO mice (e.g. 12 side buttons): their side buttons send ordinary keys or mouse buttons, so they work as far as the generic path allows, with a generic drawing. The generic path covers keyboards, mice and controllers that send standard gamepad codes; a controller without them (a racing wheel, a flight stick, an arcade stick in DirectInput mode) is listed but **not supported yet** in v1 (§5.2 Controllers). A keyboard and mouse sold together on one USB receiver is one device of kind *mouse* (§5.1 Profiles), whose keyboard keys are reached with press to find (§7.2).

### 4.2 Generic vs device-specific

- **Generic path (all devices):** Linux evdev input → remapping → uinput virtual output. Covers the vast majority of devices with zero device-specific code.
- **Per-device grab:** a mapping applies only to the device it was made for.
- **Device type and slot** (ADR 0009). The app never tells two units of the same type apart by a stored identity. A device is a **type** plus a **slot**:
  - **Type:** what the device is. A shipped device definition may list several VID:PIDs as one type when they send the same inputs (e.g. the Xbox pad over the adapter and over a USB cable, once ROADMAP M2 confirms it). Any other device is a generic type, one per bus type + vendor + product id (USB, Bluetooth, or a laptop's built-in keyboard). **Presets belong to a type.**
  - **Slot:** the Nth connected device of a type fills slot N, e.g. "Xbox One controller 2". **Device settings** (name, Global buttons, DPI stages) **and profile entries belong to a slot.** The Naga's panel in use is per slot too, but it is state, not a setting (§6.5). Elsewhere in this spec, "a device's settings" or "a device's entry in a profile" means its slot's.
  - **Slot assignment:**
    1. A device that connects takes the lowest free slot of its type. A slot is free when no connected device fills it and no virtual pad is kept for it (§5.2 Controllers). A slot held only by a kept virtual pad is still free for the device that last filled it (rule 3).
    2. Slots never renumber while devices are connected: unplugging keyboard 1 doesn't make keyboard 2 slot 1.
    3. A device that reconnects (e.g. a controller waking from sleep) goes back to its own slot, if that slot is still free for it (rule 1). While the service runs, it remembers which serial (`uniq`) filled which slot, for every device with a usable serial, not only controllers. A usable serial is non-empty, not all zeros, and not marked unreliable in the device definition (the Naga Trinity's `00000000001A` is a placeholder); a Bluetooth device's address counts as one. A device without a usable serial is matched by its USB port path instead. If neither matches, a controller can take over a kept virtual pad that has no real pad attached (as in §5.2 Controllers): the virtual pad created for keyboard or mouse output alone, which belongs to no slot, or else the only kept virtual pad of its type whose last pad had no usable serial. A kept virtual pad whose last pad had a usable serial waits for that serial only, so another pad never takes a sleeping pad's slot and player number; if that pad never comes back, its virtual pad stays until it is destroyed (§5.2 Controllers). Otherwise, or when its own slot was taken meanwhile (possible when no virtual pad held it), it takes the lowest free slot, and the service then remembers that slot for it.
    4. At service start, devices of the same type are numbered by USB port path, so the numbering survives a reboot when nothing is moved. Devices with the same port path (several pads on one xone adapter) or none (Bluetooth) are ordered by their sysfs input number (`inputN`), which is expected to follow connection order (to check in ROADMAP M0). Devices connected later follow connection order, so two identical devices plugged in during a session in a different order than their ports may swap slots after a reboot.
    5. **A restart within the session keeps the slots.** The service keeps its slot map (which serial or USB port path filled which slot) in `$XDG_RUNTIME_DIR`, like each mouse's own DPI (§5.2 Emergency stop and failures), and uses it instead of rule 4 when it restarts during the session (update, crash, forced exit). That directory is in RAM, readable only by the user and cleared at logout, so this still counts as memory only: the slot map never goes into the configuration or exports.
  - For controllers, **slot order is player order** (§5.2 Controllers): the pad that connects first is slot 1, whoever holds it.
  - **Slot names:** the GUI shows the slot number only when a type has two or more known slots ("Xbox One controller 2"); otherwise just the type name. A name the user gives ("Guest pad") replaces it, with the slot shown in the tooltip.
  - **A different connection can be a different type:** a device over a cable, a dongle or Bluetooth often reports a different VID:PID and uses another driver. Unless its shipped definition lists both, each is its own type, with its own presets. The device's tooltip says so and points to *Convert to…* (§5.1 Profiles, Presets tab).
  - `phys` suffixes like `gip0.0` (xone adapter slots) are never used. Each of a USB device's evdev nodes is identified by its **USB interface number** (the `/inputN` suffix of `phys`), **never by node name** (see the Naga note in §4.3). Remapping the Naga's side button `1` never affects the keyboard's `1`.
  - **What makes one device:** the nodes under one USB device, or under one HID device for devices behind a shared receiver (e.g. Logitech's, where each paired device has its own VID:PID). Nodes of a device without USB interfaces (Bluetooth, a laptop's built-in keyboard, I2C) are told apart by capability (keyboard, mouse, consumer keys…) in the device's node order. The exact rules, and the role names that generic devices use in input ids (§6.5), are fixed in ROADMAP T7.
- **Device-specific modules** only when unavoidable:
  - *Unlock* hidden inputs (G910: G-keys emit F1–F9 until switched to software mode via a vendor command).
  - *Hardware features* (DPI on the Naga).
- **Device visuals are data, not code:** one description file (button IDs ↔ positions) + one SVG drawing per device. Our own drawings, **no vendor images** (copyright).
- **Fallback for unknown devices:** a generic layout (generic mouse / keyboard / gamepad) + **"press the button you want to change"** detection, which works for every device.
- **Which devices are listed:** physical devices with at least one keyboard, mouse or joystick node (as udev classifies them). A device's other nodes (e.g. the G910's media keys) are grouped under it. Virtual devices of other programs (Steam, InputPlumber…) and nodes such as the power button, the lid switch or audio jacks are hidden; a *Show all devices* option shows them. Other programs' virtual devices are then listed greyed and read-only: remapping one (e.g. Steam Input's virtual pad) would mean two remappers fighting over it. Laptop touchpads are out of scope (§5.4).
  - **The app's own virtual devices** (virtual keyboards and mice, controller companions, virtual pads, the macro pointer and the absolute pointer, §5.2 Virtual devices) can't be remapped, so they are hidden too. With *Show all devices*, they are listed greyed and read-only, each with a label that says what it is, e.g. "Virtual pad for keyboard and mouse output (Input Configurator)", "Virtual device of Razer Naga Trinity (Input Configurator)", "Macro pointer (Input Configurator)". Their tooltip says that the app creates them and that they can't be remapped.
- **Known slots that aren't connected** (e.g. a controller that switched off when idle) stay in the list, greyed and marked "not connected", and can still be edited. A slot is known when it has device settings or an entry in a profile. A mouse's automatic first DPI stage (§5.1 DPI) isn't a device setting until the user edits it. The Naga's panel in use (§5.2 Naga side panels) and the "pointer speed hint shown" flag (§5.2 Virtual devices) are state, not device settings (§6.5), so they don't make a slot known either.
  - **Forget this slot** (on a slot that isn't connected) deletes its device settings (name, Global buttons, DPI stages), its state (panel in use, hint flag) and its entries in profiles; presets are kept, since they belong to the type. If no slot above it is connected, the known slots above it move down one place, with their device settings, state, profile entries and the service's slot memory, so a lone device later gets them back (otherwise a lone pad after a reboot would fill slot 1 and miss slot 2's settings); if one of them is connected, nothing moves (rule 2). Forgetting a slot whose virtual pad is kept (§5.2 Controllers) destroys that virtual pad, and the dialog says that games lose that controller. A type with no slot, no preset and no shipped definition disappears from the lists, and its type file is deleted (§6.5). It can be undone like any change (§5.2 Undo and redo).

### 4.3 Known device notes

| Device | Notes | Risk |
|---|---|---|
| Naga Trinity | **Verified** (see `spikes/README.md`):<br>• Side panel = USB interface 2, keys `1`…`=`. Match by VID:PID + interface; the node *named* "Keyboard" is not it.<br>• Panel swaps are reported on hidraw interface 1 (`05 0e <00/01/02/03>`). They need debouncing, and the panel isn't reported at startup.<br>• 7-button panel = keys 1–7.<br>• The 2-button panel's buttons emit nothing (later, Razer protocol).<br>• DPI via Razer protocol: **not yet tested**. | Low |
| G910 | **Verified:** HID++ 2.0 on hidraw interface 1.<br>• GKEY feature (0x8010) fn 2 `01` unlocks G1–G9; they then report as HID++ notifications.<br>• M1–M3 (0x8020) and MR (0x8030) report there without any unlock. | Low |
| Xbox One controller | Author connects through the **Xbox Wireless Adapter** (`045e:02fe`) with the `xone` driver (GIP protocol, not HID): **no `hidraw` node**, so games can't read around our grab. **Verified in Ember Knights (Proton):** virtual "Xbox 360 pad" with pass-through + turbo / toggle-repeat works. The grabbed real pad is still *listed* (silent) next to the virtual one ("ghost"); harmless when players join by pressing a button. **v1 decision:** a small root helper hides the real pad while it's remapped, so no game sees the ghost (`docs/adr/0001-root-helper-for-controller-hiding.md`, §6.3). Verified with Steam Input off for that game; whether it must stay off is checked in ROADMAP M2 (with the real pad hidden, Steam Input may simply wrap the virtual pad). Rumble forwarding: not verified yet (ROADMAP M2). | Medium |
| 8BitDo Ultimate 2 | **Not owned yet; spike planned once the author has one.** Has back paddles: its drawing must show them. Reportedly not exposed separately in XInput mode, only in D-Input mode / Bluetooth; behaviour differs with the 2.4 GHz dongle (unverified, to check in the spike: what the paddles emit in each connection mode). In a mode where the paddles emit nothing, the drawing still shows them, **greyed**, with a tooltip saying to switch the controller to a mode where they work (same approach as the Naga's 2-button panel). Reportedly, in XInput mode it identifies as a generic Xbox 360 pad (`045e:028e`, the same id as our virtual pad): then it can't be recognised as an 8BitDo and each mode is a separate type (presets move between modes with *Convert to…*); to check in the spike. | Medium–high, possibly firmware-limited |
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

- Turbo interval configurable per button: **default 100 ms (10/s)**. For a looping macro, the interval is the pause between loops, default 0 ms (§5.2 Macros). Either a *fixed* value, or a *random* value drawn each repetition from a range (e.g. 90–110 ms).
- For a Macro action: *Normal* = play once; *Turbo* = loop while held; *Toggle-turbo* = loop until pressed again (so the editor offers 3 choices, not 4).
- **UI labels:** this spec uses the names on the left; the GUI shows the labels on the right (§7.3). The *Disabled* action is labelled *Disable*.

  | Spec term | UI label | UI label for a Macro action |
  |---|---|---|
  | Normal | Normal | Play once |
  | Toggle | Toggle | — |
  | Turbo | Repeat while held | Loop while held |
  | Toggle-turbo | Toggle repeat | Loop until pressed again |
- Behaviours apply to **every input type, controllers included** (turbo/toggle on gamepad buttons is required). Which behaviours each *action* allows is in §5.2 Behaviours.
- **Later (not v1):** tap-vs-hold, double-tap, layers / shift button (Razer "Hypershift").

#### Macros

- **Macros have their own tab:** a list of macros on the left and the editor on the right. "Used by" shows which buttons use a macro.
- **From a button:** *Edit* or *Record a new macro for this button* opens the Macros tab with a "back to <button>" banner. *Save & go back* returns to that button (and assigns the macro if it is new). *Cancel* returns without changes.
- **Explicit Save, Discard, Undo and Redo** in the macro editor. Macros are edited as a draft, unlike button mappings, which apply instantly. Leaving with unsaved changes (another tab, or closing the window) asks for confirmation. When the GUI closes without asking (the tray's *Quit*, an update), the draft is written to a recovery file in `$XDG_STATE_HOME/input-configurator/` (outside the watched configuration folder), and the next time the GUI opens it offers to restore or discard it. The update dialog says the draft will be kept for later.
- **Recorder:** press Record, perform the actions, press Stop. New steps are inserted after the selected step, or at the end. A checkbox next to Record, **"Ignore input while this window has focus"** (checked by default), lets the user press Record, switch to the game, then come back and press Stop without recording those steps (§5.2 Macros).
- **Quick-record shortcut** (Settings): configurable as a key combination or any device button. Empty by default; when a G910 is known, the setting suggests its `MR` key. When it's a single device button, the drawing marks that button "Quick record (set in Settings)", read-only. A mapping that a preset or a Global button has for that button (e.g. from an import) is kept, shown greyed as "replaced by Quick record", like a preset mapping under a Global button. The button never causes a grab by itself: it is swallowed only when its node is grabbed anyway (the active preset has another changed mapping on that node, §5.2 Default action); otherwise, e.g. on No preset, it is only read, and also does what it does natively. Controller buttons can't be the shortcut, since grabbing one would need a virtual pad and the helper. A key combination gets no marker. A single key counts as a key combination (any keyboard). Ctrl+Alt+Backspace (the emergency stop) and Ctrl+Alt+F1–F7 are refused, with a message. A key combination is detected on the **physical keys**, like the emergency stop, so it works whatever the active preset; a button remapped to send that combination doesn't trigger it. On grabbed keyboards, its last key is swallowed (press and release), so the game doesn't receive the combination; on other keyboards the game sees it too. Works anywhere, including in games, but not while remapping is paused. The first press starts recording; the next press stops it and saves a "Quick recording N" macro (N is the lowest number not in use), assigned to no button (the user assigns it later in the GUI). The tray's *Record macro* does the same. Quick record uses the GUI recorder's options (mouse movement, cursor position on clicks), except "Ignore input while this window has focus". Setting **"Show a desktop notification when recording starts and stops"** (default on): the tray icon can't be seen during a fullscreen game, and a recording captures keystrokes.
- **Recording limits** (GUI recorder and quick record alike):
  - Only one recording runs at a time. While one runs, starting another is ignored: the tray's *Record macro* becomes *Stop recording*, and the GUI's Record button is disabled during a quick recording.
  - The tray icon shows a recording state while any recording runs (§7.10): it captures keystrokes wherever they are typed.
  - Pause, the emergency stop and any clean exit of the service (the tray's *Quit* and closing the window when it stops the service, §7.10; an update, §6.3) end a recording and keep what was captured (a quick recording is saved; the GUI recorder's steps stay in the draft), with a notification. A profile or preset switch doesn't affect it.
  - A recording stops by itself after **10 minutes**, keeping what was captured, with a notification.
- **Deleting a macro** is blocked while at least one button uses it. The delete dialog lists those buttons ("Used by") and offers **Unbind from all buttons and delete**. Unbinding follows §5.2 Profiles and state (Deleting).
- **Editor:** a timeline plus a list of steps. Select a step to edit its type and value inline. Steps can be moved up/down, duplicated or deleted.
  - **Down/up pairs are visibly linked:** the editor makes it obvious which *key up* belongs to which *key down* (same for mouse buttons), e.g. by highlighting the pair when one of them is selected. Exact design in the mockup update (roadmap M4, step 0).
  - **Multi-select:** click selects one step, Ctrl+click adds or removes one, Shift+click selects a range, Ctrl+A selects all. On the timeline, holding the left button and dragging draws a box; the steps inside it are selected on release.
  - On a selection: **delete, duplicate** (copies go right after the last selected step, same order), **move up/down**, **copy / paste** (also into another macro). With several steps selected, the inline editor shows only the shared fields: the "then wait" delay and, for taps and clicks, the hold time. Each operation is one undo step.
  - **Complete pairs by default:** selecting one half of a down/up pair for delete, duplicate, copy or cut includes its partner automatically (shown with the pair highlight). A move that would put a *key up* before its *key down* is blocked.
  - **"Allow unsafe macro"**, a checkbox **per macro** in its editor: turns off the automatic pair completion and allows a *key up* before its *key down*, so incomplete pairs can exist. Incomplete pairs are highlighted (colour or a small warning icon; style decided in the mockup update), a tooltip explains the risk (a key stays held until the macro ends), and the Macros list marks unsafe macros. The end-of-run release (§5.2 Macros) **still applies**: an unsafe macro never leaves a key held after it ends.
- **Preview** (▶ in the editor) walks through the steps on screen, highlighting each one for its delay. It sends nothing: a macro is tested for real by assigning it to a button.
- **Step types:** key down/up, key tap (with its hold time), mouse button down/up/click (with its hold time), controller button down/up/press (with its hold time; LT / RT as buttons, no stick movement, as for *Controller* actions), wheel, delay, mouse move.
  - Controller steps go where a *Controller* action on the same button would go: a pad's own buttons send to that pad's virtual pad, a keyboard or mouse button sends to "Controller 1" (§5.2 Controllers). Recording captures controller buttons too.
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

Two levels (a device is a **type** plus a **slot**, §4.2):
- **Preset**: the mappings for *one device type* (e.g. Naga "Action games", G910 "Ember Knights"). Every slot of a type sees every preset of that type, so two identical pads share their presets.
- **Profile**: a list of entries, each giving *one slot* a preset (e.g. profile "Ember Knights" = Naga "Action games" + G910 "Ember Knights" + Xbox One controller 1 "Turbo A / RB" + Xbox One controller 2 "Turbo A / RB"). A slot with no entry isn't remapped: it's on *No preset* (below).

Rules:
- A preset can be **shared** by several profiles (one mouse preset for several games, with a different keyboard preset for each), or by several slots of one profile (both co-op pads). The UI shows "Shared with …" so you know an edit affects other profiles or slots.
- **First edit of a shared preset asks first.** The dialog lists the affected profiles and slots and offers:
  - **Make a copy for "<profile>" only** (listed first as the safest): creates "<preset> (<profile>)" with the change, used only by this slot in the current profile.
  - **Apply everywhere it's used (N):** edits the shared preset, and won't ask again for that preset until the GUI is closed.
  - **Cancel** discards the change.
  - **From the Presets tab** (no current profile or slot), the dialog offers **Make a copy** (creates "<preset> (copy)" with the change, assigned nowhere) and **Apply everywhere it's used (N)**, plus Cancel. (The v3 mockup's label, "Apply to all N profiles", is wrong when two slots of one profile share the preset.)
  - **A preset shared by two slots of one profile:** the copy is named after the slot instead, "<preset> (<slot name>)" (e.g. "Turbo A (Guest pad)"), and is used only by that slot. When other profiles use it too, the copy is named after the profile, as above, and is still used only by this slot.
  - **A shared preset that is active only as a temporary preset** (§5.2 Profiles and state): the dialog offers **Make a copy** ("<preset> (copy)"), which becomes the temporary preset while the profile stays unchanged, and **Apply everywhere it's used (N)**, plus Cancel.
  - **Renaming** a shared preset never asks.
- **No preset:** every type has a built-in, read-only "No preset", meaning the device's own keys with **no interference from the app at all**: nothing grabbed, no device state changed, global buttons inactive. The device shows **Native** and every button shows its default. Exception, for controllers only: a pad on No preset is still grabbed, passed through its virtual pad and shown **Remapped** when the co-op or Controller 1 rule virtualises it, or when its virtual pad is kept after a profile switch (§5.2 Controllers). Useful when a game misbehaves with a remapped device. It can't be edited, renamed or exported. **A slot with no entry in the profile is on No preset**, and picking *No preset* in the Preset menu removes the slot's entry. It is the starting point for *New preset*. When it's active, the button editor shows a "Create a preset" call to action instead of editing controls.
- **Global buttons (per slot):** in the button editor (Devices tab), a switch **"Global button"** (hint: "same in every preset, except No preset") makes the button's mapping belong to the slot (its device settings) instead of the preset. Any action and behaviour is allowed, *Default* with *Normal* included: it keeps the button native in every preset, over the preset's mapping. The term is always "Global button" in the UI and in this spec.
  - A Global button applies in every profile and every preset of that device, **except No preset**. It takes priority over the preset's mapping for that button; the preset's mapping is kept, shown greyed as "replaced by the Global button", and comes back when the switch is turned off.
  - Global buttons have a distinct marker on the device drawing.
  - The button editor lists the profiles where a Global button is inactive because the device is on No preset there, e.g. "Not active in: Desktop (No preset)".
  - They are stored per slot, so two identical co-op pads can differ.
- **No preset (except Global buttons):** a second built-in, read-only preset, offered for devices that have Global buttons. Global buttons work; every other button keeps the device's default and can't be remapped. Global buttons are clearly marked on the drawing. The device's status follows what the service actually does (§5.2 Virtual devices): **Remapped** when a Global button grabs a node or changes the device's state, **Native** when every Global button is *Default* with *Normal*.
- **"No way back" warning:** the GUI warns when a profile-switch or preset-cycle action leads somewhere it can't be reversed from a button, e.g. M1 switches to a profile where the G910 is on No preset, or a cycle reaches a preset where that button doesn't cycle. Example message: "In Desktop, no button switches profile; use the tray to come back." Global buttons avoid this, on any preset except No preset.
- **Presets tab** (v1): lists every preset, grouped by type, and holds the conversion. *Convert to…* on a preset elsewhere (e.g. the Devices tab's Preset menu) opens this tab with the preset selected. A preset of a type with no connected device is edited from here, on the type's drawing, like a slot that isn't connected.
- **Converting a preset to another type** (v1): *Convert to…* on a preset, then pick a target among the other **known types** of the same kind (controller → controller, keyboard → keyboard, mouse → mouse). A known type is one that is connected now, or has a preset, a slot setting or a profile entry (imported ones included); a shipped definition with none of these isn't offered. It creates a **new** preset for the target, e.g. "Turbo A (8BitDo)", and never changes the original.
  - A type's **kind** comes from its device definition. For a generic device: a joystick node makes it a controller, otherwise pointer axes make it a mouse, otherwise it's a keyboard (e.g. an MMO mouse whose side buttons come from a keyboard node is a mouse).
  - Inputs are matched by their **standard role** from the device definitions (Linux standard gamepad codes: A = `BTN_SOUTH`, LB = `BTN_TL`…; standard key codes for keyboards; standard mouse buttons). Mappings, behaviours, intervals and trigger press points (as a percentage) carry over.
  - **Panel variants** (Naga side panels, §5.2): from the Naga, the 12-button panel's mappings convert and the 7-button panel's are listed under *Not on the new device*; to the Naga, each mapping fills both panels.
  - A preview lists four groups before anything is created: **Converted** (inputs on both devices), **Not on the new device** (listed and dropped, never silently, e.g. G-keys when converting to a plain keyboard), **New on this device** (start at *Default*, e.g. 8BitDo paddles), and **Reset to Default** (inputs on both devices whose action the target can't use: DPI actions on a mouse without DPI support, and *this device's preset* actions, fixed or cycle, since those presets belong to the old type). The starting DPI stage carries over only if the target supports DPI.
- **Trying changes safely:** *Duplicate preset "X"* creates "X (copy)" and makes it active in the current profile. To go back, pick the original preset from the same menu.
- **Names are unique:** profile names and macro names are unique, and preset names are unique per type. Renaming to a name already in use is refused, with a message. Names are trimmed, can't be empty, have at most 64 characters, and uniqueness ignores case ("FPS" and "fps" clash). "No preset" and "No preset (except Global buttons)" are reserved. A name that is taken gets a number: "X (copy)", "X (copy 2)"…; if a suffix would take a name past 64 characters, the base name is shortened to fit.
  - *New profile* creates "New profile" ("New profile 2", "New profile 3"… if taken), with no entries (every device on No preset), except *No preset (except Global buttons)* for every slot that has Global buttons, so a new profile is never a dead end for them.
  - *Duplicate profile* creates "<name> (copy)", using the same presets.
  - *New preset* (the mockup's "New preset from “No preset”") creates "New preset" ("New preset 2"… if taken), with no changed mappings, and makes it active for this slot in the current profile.
- **Multi-select in item lists** (Macros list, Profiles list, presets in the Preset menu and the Presets tab), with the same Ctrl/Shift/Ctrl+A rules as the macro steps:
  - **Delete:** each item follows its own deletion rule (§5.2 Profiles and state, §5.1 Macros). Items still in use are listed with their "unbind and delete" option; the others are deleted.
  - **Export:** opens the export dialog with the selected items checked.
- **Long lists:**
  - The profile list can be sorted A–Z or in a custom order (drag ⋮⋮). The same order is used in the title-bar menu and the tray.
  - The profile list has a filter field, and so does the title-bar menu.
  - The tray shows the first 7 profiles plus "More profiles…". The active profile is always listed and marked, even when it's further down the list.
  - Lists of names (e.g. "Shared with …", "Used by …") show at most 2–3 names plus a "+N" badge, with the full list in a tooltip.
- Switching:
  - the whole profile: from the title bar, the tray icon, or any button with a *Profile* action;
  - one device's preset on its own: from the device's Preset menu, or any button with a *Profile → this device's preset* action (e.g. G910 M1–M3).
- Per-application automatic switching: **later**.

#### Export and import

- **Export:** one dialog, opened from a preset, a profile or Settings (pre-checked accordingly).
  - Checkboxes per profile, preset (grouped by type), macro and **device settings** (a slot's name, Global buttons and DPI stages; the Naga's panel in use is state and isn't exported, since it describes the physical mouse), with *Check all / Uncheck all* and *All / None* per section.
  - Macros used by an exported Global button are included automatically, like those of presets.
  - Files carry **no serial, USB port path or Bluetooth address**: profiles and device settings refer to slots (e.g. "Xbox One controller 2"), and none of those is stored (§4.2). A type the app doesn't ship travels with its generic definition, so the importer can draw and convert its presets.
  - Presets and macros needed by a checked item are included automatically, marked "needed by X". Presets named by a *this device's preset* action or cycle list count as needed. Profiles named by a *Profile* action or cycle list don't, since they would pull in everything.
  - Pick the destination folder (system folder picker) and the file name.
- **Import:** pick a file, then a checklist of everything it contains, with *Check all / Uncheck all*.
  - **Conflict = same id or same name** (for presets, the same name within the same type, as for uniqueness). Conflicting items get an amber marker that says which: *"Same item (from an earlier import)"* (same id, even if renamed on either side) or *"Different item with the same name"*. Per-item choice:
    - **Overwrite:** replaces the content but **keeps the existing item's id**, so everything that uses it keeps working; references inside the imported file are redirected to it.
    - **Keep both:** the imported item gets a **new id** and the name "Name (copy)" ("Name (copy 2)"… if taken); references inside the imported file follow it to the new id.
    - **Skip** ("use mine"): references inside the imported file to the skipped item are redirected to the existing one (e.g. a friend's profile imported with *your* "FPS" preset).
  - **Dependencies** mirror export: an item needed by a checked item is checked automatically and marked "needed by X". It can be unchecked only if the same item (same id) already exists, so no imported item ever points at nothing.
  - **Slots and types:** a profile's entries and device settings refer to slots, so they apply here as they are: "Xbox One controller 2" stays unused until a second Xbox pad connects. Presets appear on every slot of their type. A preset of a type that isn't known yet makes that type known: it shows in the Presets tab and can be converted (Profiles above).
  - **Missing targets:** a *Profile → X* or *this device's preset → X* action whose target is neither in the file nor already here is reset to *Default*, and the import lists those buttons when it finishes. A missing target is removed from cycle lists; a list left empty is flagged by the "no way back" warning.
  - Imported profiles go at the end of a custom profile order.
  - **Device settings conflict** when the local slot has any non-default setting (name, Global buttons, DPI stages). Only *Overwrite* and *Skip* are offered for them; *Keep both for all* skips them.
  - Bulk buttons: *Overwrite all*, *Keep both for all*, *Skip all conflicts*.
  - "Only show conflicts" filter. *Abort* leaves everything unchanged.
  - **A file from a newer version** (a newer file format) is refused: "This file was made with a newer version of Input Configurator. Update the app first."
  - **Keyboard layout check:** the `.icx` records the exporter's keyboard layout: the first layout in KDE's list when several are configured, and the same rule for the importer. Outside KDE, the GUI's current XKB layout is used; if it can't be read, the check is skipped and the import says so. If the two differ and the file contains key actions, import warns and offers both:
    - **Keep the same physical keys** (best for games: WASD stays WASD, but an AZERTY Ctrl+Z becomes Ctrl+W on QWERTY);
    - **Keep the same characters** (best for shortcuts: Ctrl+Z stays Ctrl+Z, but key positions move).
    - Either choice applies to key actions and macro key steps only, never to inputs (the physical keys being remapped).
    - With *Keep the same characters*, a character the importer's layout doesn't have keeps its physical key, and the import lists those keys.
  - **"Export a backup before import"** checkbox, **checked by default**: before anything is imported, a **full** export (every profile, preset, macro and device settings) is saved to `~/.config/input-configurator/backups/` as `before-import-<date>-<time>.icx`. Each kind of backup (before import, before restore, before update) keeps its own last **10**; older ones are deleted automatically.
- File format: a single `.icx` file, which is a TOML document (see §6.5).

#### Backups

- **Backups** (Settings → Backup & sharing): a list of the saved backups (date, and what created it, e.g. "before importing friends.icx"). A backup is an ordinary `.icx` file, so it can be used two ways:
  - **Restore** (from this list): replaces the **entire** configuration (profiles, presets, macros, device settings) with the backup, i.e. a true rollback, including removing items added since. A backup of the current state is saved first, so a restore can itself be undone. A full backup also stores the active profile and the profile order (list order and sort mode), and Restore applies them. Switching to the restored active profile follows the usual rule (macros and repeats stopped, everything released). Other app settings (tray, quick-record shortcut…) are not part of backups and stay unchanged, except with a *before update* backup (below).
  - **Import** (like any `.icx`): merges chosen items into the current configuration, e.g. to get back one preset deleted last week without losing everything changed since. Items added since the backup are not removed.
  - **Before an update that changes the file format**, the service saves a full backup (`before-update-<old version>-<new version>.icx`) before migrating the files. This kind of backup also carries the app settings, and restoring it applies them, so a rollback (§6.3) doesn't leave the older app with a `settings.toml` it can't read.

#### DPI

- Set DPI stages for supported mice (Naga Trinity first). **The stages belong to the mouse's slot** (its device settings, like Global buttons, §4.2), so DPI actions work the same in every preset, Global buttons included. A mouse has between **1 and 10** stages, set by the user.
- A stage is **one DPI value**, used for both axes in v1 (separate X / Y values: later). The allowed range and step come from the device definition; the Naga Trinity's are checked in the DPI spike (ROADMAP M2).
- A new mouse slot has **one stage**, set to the DPI read from it when it connects. This automatic stage is a default, not a saved setting: it isn't written to disk, doesn't make the slot known (§4.2) and doesn't count as a conflict on import, until the user edits the stages.
- A DPI action or starting stage that points at a stage the mouse no longer has uses its last stage.
- *Next / previous stage* from a DPI that isn't one of the stages (e.g. the mouse's own DPI) goes to the first stage above it / the last stage below it, wrapping around.
- Editing the value of the stage in use applies it to the mouse at once. Deleting the stage in use keeps the current DPI until the next DPI action or preset change.
- Each preset can pick a **starting stage**, applied when the preset becomes active. The default is **Mouse's own DPI**: the DPI read from the mouse when it connected, as with *No preset*.
- A stage changed by a button lasts until the mouse's preset changes or a profile is selected (even one that keeps the same preset for the mouse), and isn't saved. A pause or an emergency stop doesn't end it: resuming restores the DPI that was active when the pause started, as a temporary preset survives a pause (§5.2 Profiles and state).
- Naga DPI uses the Razer protocol: **not yet verified on hardware** (first task of roadmap M2).
- **Volatile only:** DPI is written to the mouse's working memory, never to its onboard storage (the Razer protocol's "no store" variant), so a replug or power cycle always gives the mouse back its own settings. The service reads the current DPI when the mouse connects and restores it for No preset, pause, emergency stop and clean exit.

#### Safety

- **Emergency key combination** (fixed, not remappable, works whatever the config) that immediately releases all devices and stops all macros / turbos. It is detected on the *physical* keys before any remapping, on any keyboard. On grabbed keyboards, Backspace is held back so the desktop doesn't act on the combo (exact rule in §5.2 Emergency stop and failures). **Decided: hold `Ctrl+Alt+Backspace` for 2 seconds.** It exists on every keyboard, holding prevents accidental triggers, and it doesn't collide with KDE shortcuts.
- **What the emergency stop does:** a **full release** (§5.2 Presses, releases and grabs): every macro and repeat stops, every device goes back to how it is without the app, and the virtual devices are destroyed. The service then stays **paused** (same state as "Pause remapping") until the user resumes from the tray or the GUI. It shows a desktop notification.
- **Detection:** the service reads *every* keyboard, grabbed or not, to see the combo. It can only swallow the keys on grabbed keyboards; on others the desktop also sees Ctrl+Alt+Backspace, which is harmless for a KDE session (the focused app does receive it, §5.2 Emergency stop and failures).
- If the service crashes or stops, devices are released: the kernel does this automatically when the grabbing process dies. Repeating actions must never outlive the service. On a clean exit, the service does a full release (§5.2), which also restores the G910's hardware mode and the mouse's DPI. A *hung* service, and the device state a crash leaves behind, are handled too (§5.2 Emergency stop and failures).
- Mapping changes are applied live, no restart needed.

#### Feedback and testing

- **Live feedback** in the Devices view: while the GUI is open, pressing a button shows a small strip with what it does, e.g. *"Side 3 → Ctrl+C"* or *"Side 3 → A, repeating 9.8/s"*. Since virtual devices can't be read back, the engine reports what it emits over IPC. The stream exists only while a GUI is connected and is **never written to a log** (it contains keystrokes).
- A full **Test** view (raw events and emitted events side by side, scrolling like a log) is part of **v1**. Where it lives in the UI is designed in the mockup update (roadmap M4, step 0). Same stream rules as live feedback.

### 5.2 Detailed behaviour rules

These rules are normative: they settle cases the mockup doesn't show.

**Default action.** *Default* means "what this input does with No preset" (the device's own behaviour). A **changed mapping** is anything other than the *Default* action with the *Normal* behaviour: *Default* with *Turbo* is a changed mapping. A preset with no changes sends the same output as No preset, but the device may still show **Remapped**, because the service changes its state (e.g. G910 G-keys unlocked, below).
- G910 G1–G9: with No preset the G-keys are **not unlocked**, so they type F1–F9 (hardware). With *No preset (except Global buttons)* they're unlocked only if a Global button with a changed mapping is on a G-key. In any other preset the service unlocks them, and *Default* for G1–G9 means "emit F1–F9", so unchanged keys keep working. M1–M3 and MR send nothing on their own, so their *Default* is "nothing". (The mockup's "Default: Nothing" for G-keys is wrong.)
  - **Press to find on a G-key under No preset:** G1–G9 then send F1–F9. Whether the service can tell them from the real F1–F9 keys (different `MSC_SCAN` values) is not verified yet (ROADMAP M2). If it can't, pressing G1 under No preset selects F1.
- Naga: the two buttons behind the wheel currently emit **mouse buttons 4/5** (BTN_SIDE / BTN_EXTRA), not DPI changes. The UI names them "Button behind wheel (front/back)", and their *Default* is what they emit. DPI change is an action the user can assign to them. (The mockup's "DPI up/down" labels are wrong.)

**Presses, releases and grabs.**
- **A release goes to whatever handled the press.** Once a physical press has started an action, its release ends that same action, even if the mapping, the preset or the profile changed in between (live edit, profile switch, cycle preset…). Example: M1 switches profile on press; its release does nothing in the new profile.
- **Outputs are reference-counted.** A virtual key or button stays pressed as long as at least one source holds it (a physical input, a toggle, a turbo, a macro). Example: two buttons mapped to Ctrl; press both, release one: Ctrl stays held. A real pad's A and a key mapped to pad A combine the same way.
- **Axes combine too:** a d-pad direction (the hat axis) is counted per direction, like a button; opposite directions held at once give neutral on that axis. A trigger sends the highest of its real analog value and any full press from a button source (e.g. a keyboard key sending RT to Controller 1).
- **When a source stops**, everything it held is released: device unplugged, pause, emergency stop, and, for toggles, repeats and macros, a profile or preset switch. A device that disappears releases every output its inputs were holding. A button physically held with a *Normal* mapping isn't stopped by a profile or preset switch: its output stays until the button is released (first rule above).
- **Full release** (pause, emergency stop, clean exit, inactive session): cancel every macro and repeat, release everything the virtual devices hold, ungrab every node, put the G910 back in hardware mode, restore each mouse's own DPI, have the helper un-hide every real controller, and destroy the virtual devices. Every list of "what is undone" in this spec refers to this one.
- **Grab policy:** the service grabs an evdev node only when the active preset or a Global button has at least one changed mapping (§5.2 Default action) on that node. A preset mapping replaced by the Quick record shortcut (§5.1 Macros) or by a Global button doesn't count. Exceptions: co-op pads (Controllers) and key capture (Keys). Examples: a G910 preset that only changes G-keys grabs no evdev node (G-keys arrive over hidraw); a Naga preset that only changes side-panel keys grabs only the side-panel node, so pointer motion is untouched.
- **A node is grabbed only once none of its keys or buttons is held.** The desktop saw those presses from the real device; after a grab it would never see their releases, so the keys would stay stuck. The service waits until every key on the node is released, then grabs it. There is no timeout: while it waits, the GUI shows "Waiting for you to release <key>" on that device, and the new mappings for that node aren't active yet.
- **A grab that fails** because another program already grabs the node (e.g. input-remapper, keyd): the device stays native and shows **Error**, "Another program is using this device", naming that program when the service can find it (best effort). Running alongside other programs that grab devices isn't supported. The grab is retried on replug, resume, or the next profile or preset change, never in a loop. InputPlumber is detected separately (§6.3).
- **Keys held elsewhere combine with remapped output.** The service never releases or hides what the user holds on other inputs: Shift held on the keyboard plus a mouse button mapped to Ctrl+C gives Ctrl+Shift+C, and a macro played while the user holds a key plays with that key held. Games rely on this (Shift + a remapped key).
- **Kernel key repeat** (events with value 2) is never a press: it doesn't toggle, start a turbo or restart anything. It is dropped on grabbed nodes, since the desktop does its own key repeat, and virtual keyboards don't turn on kernel repeat.
- **The service never reads or grabs its own virtual devices.** It recognises them by their sysfs path (under `/devices/virtual/`) plus a `phys` string of its own, never by name. This matters most for virtual pads: the user can read them, and they look exactly like a real Xbox 360 pad.

**Behaviours.**
- Turbo interval = one full press+release period: 100 ms means 10 presses/s, held for 50 ms and released for 50 ms. The first press is emitted **immediately** on the physical press.
- **Minimum interval 40 ms** (25/s), so each repeat is held at least 20 ms and released at least 20 ms. Shorter presses can fall between two frames of a game running at 60 fps and be missed.
- **Shortcuts need longer:** a shortcut's minimum interval grows by **10 ms per modifier** (Ctrl+C: 50 ms), because its presses and releases are sent 5 ms apart (§5.2 Keys).
- **Maximum interval 10 s**, for a fixed value and for the top of a random range (a macro's pause between loops: 60 s, §5.2 Macros).
- Random interval: a new period is drawn uniformly in [min, max] for **every** repetition, and the press lasts half of it. The UI ensures min ≤ max and min ≥ the action's minimum interval (40 ms, more for shortcuts; 0 ms for a macro's pause between loops, whose 40 ms minimum applies per loop, §5.2 Macros).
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
  - **Hold for DPI stage X:** on release, the DPI goes back to the value active at the press. Holds stack: while several are held, the latest one applies; releasing one returns to the latest one still held, and releasing the last returns to the DPI from before the first hold. A *Set DPI stage* or *Next / previous stage* during a hold changes that return value, not the current DPI. A profile or preset switch while it's held ends the hold, and the new preset's starting stage applies (the mouse's own DPI on No preset or when the preset has no starting stage).
- **Editor rules:** the editor only offers the behaviours valid for the chosen action, and hides the behaviour section when only Normal applies. Switching to an action that doesn't support the current behaviour sets it to Normal; switching back restores it ("remember previous settings", GUI-only rules). When an input's *Default* is "nothing" (G910 M1–M3 and MR, inputs with no Xbox 360 equivalent on a virtual pad), *Default* allows only Normal, so the behaviour section is hidden.
- **Wheel steps** can be remapped too, but can't be held, so they only support Normal. A wheel step mapped to a key or button sends a tap.
- **Tap duration:** anything sent as a quick press-and-release (a wheel step mapped to a key, a macro's *key tap* or *click* created by hand) is held for **30 ms**. A recorded tap or click keeps its measured hold time, and every tap/click step's hold time is editable, from 1 ms to 10 s.
- **High-resolution wheel:** mice like the Naga report each wheel movement twice, as `REL_WHEEL` and `REL_WHEEL_HI_RES` (120 units per notch), and the desktop uses the hi-res one. When a wheel direction is remapped, both are suppressed together; on pass-through both are forwarded. A *Wheel* action sends both (1 notch and 120 units).
- **Partial hi-res steps:** some wheels (e.g. free-spinning ones) send less than 120 units at a time. A remapped wheel direction fires once per 120 units added up in that direction.

**Macros.**
- *Normal* (play once): the macro plays to the end even if the button is released. A press of the same button while it's still playing is ignored.
- **Several macros can run at once:** different macros, or the same macro on different buttons. Their outputs combine like any other sources (reference counting).
- **Saving a macro while it runs:** a run already under way keeps the version it started with; the next run, or the next loop of a looping macro, uses the saved version.
- *Turbo* / *Toggle-turbo*: the macro loops, with the button's interval used as the **pause between loops** (UI label "Pause between loops"), **default 0 ms** (the turbo's 100 ms default doesn't apply). The pause can be 0 ms, but one loop (its steps' delays and hold times plus the pause) lasts at least **40 ms**: a shorter loop waits until 40 ms have passed.
- **Stopping** a macro (release, second press, profile switch, pause, emergency stop) cancels it at once and releases every key and button it pressed.
- **End of run:** anything a macro still holds when a run ends normally is released too (e.g. a *key down* without its *key up*).
- **Delays:** each step has a "then wait N ms" delay *after* it. *Fixed* mode uses one value for all steps. The last step's delay only matters when looping. A random range is drawn uniformly in [min, max] for each step on every run, like the turbo's random interval; the editor ensures min ≤ max. A delay, and the pause between loops, is at most 60 s.
- **Recording** captures events as they reach the desktop: after remapping for grabbed devices, raw for the others. If a button with a turbo or a macro is pressed while recording, its emitted output is recorded as it happened (every repeat, every macro step).
- **Recorded presses become taps when possible:** a key down and its key up with no other event in between become one *key tap* step that keeps the measured hold time ("Tap A, held 80 ms"). Otherwise (e.g. Shift held while other keys are typed) they stay separate *key down* / *key up* steps. Same for mouse buttons (*click*).
- **What the recorder ignores:** with **"Ignore input while this window has focus"** checked, events are recorded only while the GUI window doesn't have focus. In every case, releases at the start whose press wasn't recorded are dropped, and so is the click that pressed *Stop*.
- The record shortcut itself isn't recorded. When it's a key combination, the presses of its other keys that reached the desktop before its last key (e.g. Ctrl and Alt of Ctrl+Alt+R) are dropped from the end of the recording. Mouse movement is recorded only if the option is on; it's merged into relative moves of at least 3 units, grouping motion within ~120 ms. With "cursor position on clicks" (KDE), each click step stores the absolute position.
- **Absolute positions** are in KDE's **logical pixels**: the coordinate space covering all monitors, after display scaling (a 3840×2160 screen at 150 % is 2560×1440). Verified at 100 % only; other scales are checked in roadmap M3.
- **Outside KDE**, the app can't read the screen layout or the cursor position: a macro with absolute positions doesn't run, and a notification says why. The absolute step type and the "cursor position on clicks" recording option are greyed out, with a tooltip.
- **Screen layout check:** a macro with a position outside the current layout doesn't run. A notification says why ("Macro X uses a position outside your current screens"), and the editor marks those steps.
- A macro with absolute positions **stores the screen layout it was recorded or created on** (e.g. "recorded on 3840×1080: 2 screens of 1920×1080 at 100 %"), including each screen's scale, and the editor shows it. A position can stay on-screen yet point at something else after a resolution change (800,1000 on 1920×1080 vs on 3840×2160). How this information is presented is tested in the mockup update (roadmap M4, step 0).

**Emergency stop and failures** (why these rules fit together: ADR 0004).
- **The combo:** either Ctrl and either Alt (AltGr included) plus Backspace, all on the **same keyboard**, checked on the physical keys.
- **Holding back Backspace:** Ctrl and Alt reach the desktop normally, since nothing can tell yet that the combo is starting. When Backspace is pressed on a grabbed keyboard while Ctrl and Alt are held, it is held back (not sent, no repeat). If the combo is broken before 2 s (Backspace, Ctrl or Alt released), the held-back Backspace press goes to the engine first, as if it had just arrived (so its mapping in the active preset applies), then the event that broke the combo, so a normal Ctrl+Alt+Backspace still works, just late. Once the 2 s are reached the stop fires and Backspace is never sent.
- On a keyboard that isn't grabbed, the desktop sees the combo as usual. Harmless for a KDE Wayland session, but the focused app receives about 2 s of auto-repeated Ctrl+Alt+Backspace (what common apps do with it is checked in ROADMAP M0); on **X11** with the `terminate:ctrl_alt_bksp` option it would kill the X session, so the README mentions it.
- **The emergency stop doesn't depend on the engine.** It is detected where events are read, before the engine. The stop first asks the engine for a full release (§5.2 Presses, releases and grabs). If that hasn't finished within **200 ms** (engine stuck), the service saves the paused state and exits at once **with an error code**: the kernel releases every grab when the process dies, and the helper un-hides the controllers when the connection drops. systemd then restarts the service, which starts paused (the saved state) and sets the devices right (below).
- **Watchdog:** the engine reports to systemd every second (`WatchdogSec=5s`). If it stops reporting (hung, not crashed), systemd kills and restarts the service, which releases the grabs. The user unit restarts the service on any abnormal exit (`Restart=on-failure`), with a systemd start limit loose enough that restarts never stop before the crash-loop guard applies.
- **Crash-loop guard:** after **3 abnormal exits** (crash, watchdog kill, or the emergency stop's forced exit) within **5 minutes**, the service starts paused and shows a notification saying why. That paused state is saved like any other (Profiles and state), so a reboot doesn't restart the loop.
- **Device state after an abnormal exit:** a crash or forced exit leaves the G910's G-keys unlocked and the mouse on the app's DPI. So at every start, the service first puts the G910 back in hardware mode, then applies the profile. It keeps each mouse's own DPI (read when the mouse connects) in `$XDG_RUNTIME_DIR`, so a restart in the same session restores the real value instead of taking the app's DPI for the mouse's own.
- **An invalid configuration never grabs anything.** A preset, profile or settings file that can't be read at startup is skipped and reported (notification and GUI); its devices stay native. The one exception is a pad that the co-op or Controller 1 rule virtualises (§5.2 Controllers): it is passed through unchanged, so player order holds, and shows **Error**. A file that breaks during a session is reported too, but its last good version stays in use (§6.5).
  - An unreadable `settings.toml` at start: the service starts **paused**, with default settings, and says so.
  - **A broken file is never overwritten automatically**, not even by a change that would normally rewrite it (e.g. a new input added to a generic type file, §6.5). The GUI marks it and offers *Reset*, which writes a fresh file with the **same id**, taken from the file name (§6.5): an empty "Recovered preset" (of the type its folder names), "Recovered profile" or "Recovered macro" (numbered if taken), default device settings, or default settings. *Reset* keeps the broken file as `<name>.broken` and can be undone. Until then the item is read-only in the GUI.
  - **The state file** (§6.5) isn't configuration: if it can't be read, the service keeps it as `state.toml.broken`, starts **paused** (it can't tell whether it was), uses the first profile in list order, and says so.

**Virtual devices** (ADR 0005).
- **One virtual device per physical device the service emits for** (a device with a grabbed node, or one whose vendor inputs are in use, e.g. G910 G-keys), with a stable name and ids, e.g. "Razer Naga Trinity (Input Configurator)". KDE stores pointer settings (speed, acceleration…) per device, so the user sets the virtual device's settings once and KDE remembers them, separately for each mouse. From slot 2 on, the name carries the slot number ("Razer Naga Trinity 2 (Input Configurator)"), so two identical mice keep separate KDE settings; like everything else, the name follows the slot (§4.2). The exact naming and ids are fixed in roadmap item T.
  - **Pointer speed hint:** when a change will start grabbing a mouse's pointer node (e.g. remapping mouse button 4), the button editor shows a one-time hint for that mouse: its pointer speed and acceleration now come from "<mouse> (Input Configurator)" in KDE's mouse settings. Whether it was shown is kept per slot in the state file (§6.5).
- **Capabilities and lifetime:** uinput fixes a device's capabilities when it's created, so each virtual keyboard/mouse (controller companions included) is created with a fixed full set: every key, the mouse buttons, the relative axes and the hi-res wheel. Joystick and gamepad button codes (`BTN_JOYSTICK`…, `BTN_GAMEPAD`…, `BTN_TRIGGER_HAPPY`…) and tablet codes (`BTN_TOOL_*`, `BTN_TOUCH`) are left out, so udev and game libraries never take it for a pad or a tablet. A mapping change never needs it recreated. It is created the first time the service emits for that physical device and kept until the device disconnects or a full release (§5.2 Presses, releases and grabs), not destroyed on a profile or preset switch, so KDE doesn't see it unplugged and plugged in again. How KDE classifies such a device is checked in ROADMAP M1 (ADR 0005).
- Keyboard LEDs (Caps / Num / Scroll Lock) that the desktop sets on a virtual keyboard are forwarded to the real keyboard behind it.
- Each controller has its own virtual pad (see Controllers).
- **Which virtual device sends an output:** the virtual device of the physical device whose input triggered it, including a macro's key and button steps. Macro mouse moves go through the macro pointer (below); controller output follows Controllers.
  - A controller's virtual pad never sends keys or mouse events, so udev and games keep seeing it as a pad only. The first time one of a controller's buttons sends a key or mouse action, the service creates a companion keyboard/mouse virtual device for that controller, with a stable name and ids like the others.
- **Macro mouse movement** goes through one dedicated virtual pointer, "Input Configurator macros". The setup text suggests setting it to flat acceleration once in KDE's mouse settings, so relative moves stay predictable. It is created when an active preset or Global button uses a macro with relative moves, and the absolute pointer (§5.1 Macros) when one uses a macro with absolute positions. Both are kept until a full release and never created per run: KWin needs a moment to map a new device, so a first run would miss its first moves.
- **Device status in the GUI** must reflect exactly what is happening. Each device shows one status, the first that applies in this order:

  | Status | When |
  |---|---|
  | **Not connected** | a known slot that no device fills (§4.2) |
  | **Paused** | remapping is paused; every device behaves natively |
  | **Error** | its preset, profile entry or device settings can't be read and there is no last good version (at startup), the service has no access to its nodes, or another program has grabbed one of them (Presses, releases and grabs). It behaves natively, except a pad that the co-op or Controller 1 rule virtualises, which is passed through unchanged (Emergency stop and failures); the tooltip says why. |
  | **Waiting for you to release <key>** | its new mappings wait for a key to be released before the grab (§5.2 Presses, releases and grabs) |
  | **Remapped** | the service interferes with the device in some way: it grabs at least one of its nodes, or has changed its state (G910 G-key software mode, DPI). This holds even if no key is actually changed, e.g. a co-op pad grabbed only so that all pads of its type are virtualised. |
  | **Native** | the service doesn't interfere with the device at all. It may still *read* it without affecting it (emergency stop, press to find). |

  - Shown next to the status, not instead of it: a temporary preset (§5.2 Profiles and state), "Using the last good version of <file>" when a file broke during the session (§6.5) and, for controllers, a missing helper (ghost pad visible, §5.2 Ghost controller). Exact wording and look: mockup update (roadmap M4, step 0).
- Later (after v1): copy the real device's KDE pointer settings to its virtual device automatically.

**Keys and keyboard layout.**
- Key actions store **evdev key codes**, i.e. physical key positions (e.g. `KEY_Q`), not characters.
- The GUI displays labels in the user's current XKB layout. On an AZERTY layout, `KEY_Q` is shown as "A".
- Key capture records the evdev code of the physical key pressed. It completes on the first press of a key that isn't a modifier, with the modifiers held at that moment (Ctrl+Shift+S). A modifier on its own (Shift) completes when it's released with no other key pressed.
- **Searchable key list** next to the capture field: every key the app can send, including keys the user's keyboard doesn't have (F13–F24, media keys…), searchable by name.
- **While a key field is listening, the service grabs every keyboard node without pointer axes**, so that keys the desktop would otherwise take first (Meta, Meta+…, Alt+Tab, Alt+F4, Print, media keys, Ctrl+Alt+F1–F7, custom KDE shortcuts…) can be captured and never reach the desktop. Each keyboard is grabbed once none of its keys is held (same rule as any grab). A node with both keys and pointer axes (the main node of some gaming mice) is only read, so the pointer and *Cancel* keep working; its keys are captured but also reach the desktop. The grab ends on capture, on Cancel (with the mouse), when the GUI disconnects, and after a hard timeout of 10 s. The emergency stop keeps working during capture. Capture works while paused too: the user starts it and it ends within 10 s, and the device status stays **Paused**.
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
- The virtual pad is an "Xbox 360 pad" (`045e:028e`) with the **standard Xbox 360 buttons and axis ranges**, whatever the real pad's model. The service scales the real pad's axis values to those ranges, so any real pad can drive any virtual pad (e.g. one created before a real pad connected, below). Real inputs are matched to Xbox buttons by their **standard role** (A = `BTN_SOUTH`…, as in preset conversion, §5.1 Profiles).
  - **Pads of other models** (e.g. a DualSense) are therefore seen as Xbox pads while virtualised. The *Create a preset* prompt for a pad whose device definition doesn't mark it as Xbox-type (generic pads included) warns: "This controller will be seen as an Xbox pad while remapped: no gyro, touchpad or PlayStation features". The same warning is shown in the GUI when a choice would make such a pad Controller 1 (below): assigning a *Controller* action, or picking a preset that uses one. The service never waits for it: when it happens without the GUI (hotplug, a profile switch from a button), a desktop notification says so.
  - **Kept open for a later virtual pad that copies the real model** (§5.3): the virtual pad's identity (name, VID:PID, version, button labels) comes from data, the device definition (roadmap T7), with Xbox 360 as the default, and nothing in the code assumes it. One real pad maps to a **group** of virtual nodes, even though v1 creates only one per pad.
  - Inputs with no Xbox 360 equivalent (8BitDo back paddles, Steam Controller back buttons, extra buttons of a generic pad) send nothing on the virtual pad: their *Default* is "nothing", shown as "Default: nothing on the virtual pad". To confirm in each device's spike. A pad with no standard roles at all (e.g. a generic DirectInput pad sending `BTN_TRIGGER`, `BTN_THUMB`…) would send nothing on a virtual pad, so the co-op and Controller 1 rules **never virtualise it automatically**: it stays Native. Such a controller (a racing wheel, a flight stick, a DirectInput arcade stick) is **not supported yet** in v1: listed, greyed and read-only, with a tooltip saying so (like the Naga's 2-button panel), since a virtual Xbox 360 pad would drop its axes and buttons.
- **Several identical controllers (couch co-op) are supported in v1.** Each real pad fills its own slot (§4.2), so it gets its own virtual pad and its own entry in the profile.
  - The GUI must tell them apart: an *Identify* button rumbles the selected pad (two 300 ms pulses), and the user can rename each slot (e.g. "Guest pad").
  - **Pads are told apart by slot**, i.e. by connection order (§4.2), not by unit: the pad that connects first is slot 1, whoever holds it. The reference xone pad's `uniq` is a real per-unit value (verified 2026-11-22, `spikes/README.md`); it is used only in memory, to send a pad waking from sleep back to its own slot. **Two identical pads are supported in theory but untested** (the author has no second identical pad).
  - A new slot starts with **No preset**. Both slots of a type see the same presets, so giving the second pad the first one's preset is one pick in its Preset menu.
  - **One pad virtualised ⇒ all pads of that type virtualised:** as soon as one pad gets a virtual pad, every connected pad of the same type is grabbed and gets its own virtual pad (pure pass-through if it has No preset). Reason: **player order**. A Native pad exists from the moment it connects, while a virtual pad is created later, so games could number a friend's Native pad before the remapped one. With every pad of the type virtualised, all virtual pads are created in connection order (see Player order). Such a pad shows **Remapped**, since the service does grab it.
    - The rule is **per type**. A Native pad of another type (e.g. a friend's DualSense) is left alone, because a virtual Xbox 360 pad would lose its own features (gyro, touchpad…). It can still be numbered before the remapped pad; connecting it after avoids that. The one exception is a pad that must become Controller 1 (below).
  - **Player order:** virtual pads are created in the order the real pads connect (at service start, in slot order, §4.2). Games number players in that order. Across types, player order is also connection order: at service start, pads of every type are ordered together by USB port path, then `inputN` (§4.2 rule 4), not grouped by type.
- **Controller output from a pad's own buttons** (a *Controller* action or a macro's controller steps) goes to that pad's own virtual pad, so in co-op each player's remaps stay on their own controller.
- A virtual pad is created when the active profile maps its real pad (a preset other than No preset, or the co-op rule above), or when any active preset or Global button uses a *Controller* action or a macro with controller steps (so the pad exists before the macro first runs). It then lasts as described below (*A virtual pad survives…*). A keyboard or mouse button can drive a virtual pad even without a real controller.
  - **Such output goes to "Controller 1"**, the first virtual pad in player order, and combines with that pad's own input (reference counting). Use case: a mouse button that sends A with turbo for the player holding the pad.
    - **How the GUI names a player position:** "Name (Slot)", i.e. the position, then the slot that holds it, named as in §4.2 Slot names, e.g. "Controller 2 (Xbox One controller 1)" or "Controller 1 (Guest pad)". When no real pad is attached (a virtual pad created for this output alone), the label is "Controller 1 (no controller connected)".
  - If no real pad is virtualised but one with standard roles is connected (Native), the first such pad in player order is virtualised (pure pass-through if it has No preset, shown **Remapped**, hidden by the helper) and its virtual pad is Controller 1, whatever its model (with the warning above for a pad that isn't Xbox-type). The co-op rule above then applies to its type.
  - If no such pad is connected, a virtual pad is created for this output. It belongs to no slot. The first real pad with standard roles that connects, of any type, then takes it over (as after sleep) and fills the lowest free slot of its own type, so it becomes player 1 instead of player 2.
  - Later (not v1): a target picker in the action, e.g. a keyboard's own virtual pad for a second player on keyboard.
- **A virtual pad survives its real pad disconnecting** (xone pads switch off when idle) **and profile switches.** It stays, silent, and the real pad is attached to it again when it reconnects (it goes back to its slot, §4.2 rule 3), so games keep the same controller and player number. This includes pads virtualised only by the co-op rule or as Controller 1.
  - A profile that no longer needs it (e.g. the pad's slot is on No preset there) keeps it as pure pass-through, shown **Remapped**, so a profile switch never makes a game lose a controller.
  - It is destroyed on a full release (pause, emergency stop, clean exit, inactive session; §5.2 Presses, releases and grabs), and when the active profile doesn't need it while no real pad is attached to it (its pad disconnected, or it was created with no real pad). After a resume, only the pads the active profile needs are virtualised again.
- Later: stick movement remapping, deadzones and sensitivity, and keys mapped to stick movement (**not in v1**: a key can't move a stick).
- **Rumble** sent by a game to the virtual pad is forwarded to the real pad.

**Ghost controller (v1 handling, see §4.3 and ADR 0001).**
- **While a pad has a virtual pad, the root helper (§6.3) hides the real pad from every program**, games or not. Programs that already had it open drop it. Games only see the virtual pad.
- **Whenever the virtual pad goes away, the real pad is un-hidden at once:** pause, emergency stop, the pad disconnecting while the active profile doesn't need its virtual pad (Controllers), service crash or exit. Games then see the real pad appear as a newly connected controller.
- A virtual pad that survives its real pad sleeping (see Controllers) keeps the real pad hidden; the helper opens it for the service when it reconnects.
- **A new pad of a type that has virtual pads is hidden from the start.** While a type has virtual pads, the helper keeps a rule for that type's VID:PIDs, so a newly connected pad of that type is created hidden and opened through the helper, as after sleep. Games never see it for a moment before its virtual pad appears, so they can't give it a player number. The rule covers joystick nodes and the hidraw nodes of the same HID device only, and goes when the type's last virtual pad does.
- **If the user declined the helper** (it is offered at first run, §6.3): controllers are still remapped, the ghost pad stays visible, and the controller view explains it and offers to install the helper. Keyboards and mice are unaffected.

**Naga side panels.**
- A Naga preset stores mappings **per panel** (12-button, 7-button), independently.
- **The panel in use** is the one selected in the GUI, which shows all three panels. A hidraw swap report, accepted once the same value has held for 1 s, selects the new panel automatically, and so does a key above 7 (⇒ 12-button panel).
- The selection is saved per slot in the state file (§6.5), and the service uses it at start. A panel swapped while the mouse was unplugged isn't reported: the user selects it in the GUI.
- A swap report `00` (panel removed) is ignored: the selection stays as it was.
- The GUI marks the panel in use as **"In use"** (the mockup's "detected" label is replaced).
- The 2-button panel is shown as "not supported yet".

**Profiles and state.**
- The service restores the **last active profile** at start. If it no longer exists or can't be read, the service uses the first profile in list order and says so (notification and GUI); if no profile is usable at all, it creates an empty "Default profile", as at first run.
- *Next / previous profile* follows the profile list order shown in the UI (custom or A–Z), wrapping around. A profile *cycle* goes to the next profile of its own list (picked and ordered in the button editor), wrapping around; if the current profile isn't in the list, it goes to the first one.
- **Temporary device preset:** a button with *Profile → this device's preset* only overrides that device's preset in the running session. The profile file is not changed. The override ends when a profile is selected (including re-selecting the current one) and when the service restarts; a pause doesn't end it. The GUI shows it as temporary, e.g. "Action games (temporary; the profile uses FPS)". Choosing a preset from the GUI's Preset menu changes the profile, as before, and ends the override. While a temporary preset is active, the Devices tab edits it, with its temporary label visible. Deleting a preset that is active only as a temporary preset isn't blocked: it ends the override, and the device goes back to the profile's preset. A *cycle* action goes to the next preset of its own list (picked and ordered in the button editor), wrapping around; if the current preset isn't in the list, it goes to the first one.
- **Switching profile** stops every running macro and repeat first and releases every toggle, on every device, including Global buttons and devices whose preset doesn't change. **Switching one device's preset** (from a button or the Preset menu) does the same only for what that device's inputs started.
- **Feedback without the GUI:** a profile or device-preset switch made from a button shows a desktop notification (e.g. "Profile: Ember Knights"), and so can a DPI change made from a button ("DPI 1800, stage 2"), except *Hold for DPI stage*, which would notify on every press. Settings: "Notify on profile switch" (default on) and "Notify on DPI change" (default off). A new notification of the same kind replaces the previous one instead of stacking. Fullscreen games or Do Not Disturb may hide notifications; the tray icon's tooltip always shows the active profile (§7.10).
- **Deleting** follows one pattern: blocked while in use, with a one-click way to unbind first (same as macros, §5.1 Macros).
  - **Unbinding** resets a button to its *Default* action and *Normal* behaviour. A Global button is turned off instead, so each preset's own mapping for that button comes back.
  - **A preset used by profiles:** the dialog lists those profiles and offers **Switch them to No preset and delete**. A slot that has Global buttons goes to *No preset (except Global buttons)* instead, as with *New profile*, so its Global buttons keep working. If the preset was active, its device goes back to Native at once (or keeps only its Global buttons). The preset is also removed from every *cycle* list; a list left empty is flagged by the "no way back" warning. Buttons and Global buttons with a *this device's preset → X* action pointing at it are listed too, and are unbound.
  - **A profile:** its presets are kept. The last remaining profile can't be deleted. If it's the active profile, the service switches to the next one in list order. If buttons have a *Profile → X* action pointing at it, deletion is blocked, with **Unbind from all buttons and delete** (those buttons are unbound). The profile is also removed from every profile *cycle* list; a list left empty is flagged by the "no way back" warning.
- **First run:** one profile named **"Default profile"**, with no entries, so every device is on No preset. Everything is Native and nothing is grabbed until the user changes something: installing the app never changes how devices behave by itself.
- **A profile entry that can't be used** (a preset id that no longer exists, or an entry broken by a hand edit) counts as no entry: the slot is on No preset. A missing preset id is also reported like a broken file (§6.5).
- Hotplug: a device that appears takes its slot (§4.2) and gets that slot's preset from the active profile at once. A device that disappears is released, and the macros and repeats its inputs started stop (a controller's virtual pad stays, see Controllers).
- **Suspend, resume, user switching:** before suspend (logind delay lock), every macro and repeat stops and everything the virtual devices hold is released, so no key is stuck on resume. It isn't a full release: virtual devices are kept and hidden pads stay hidden, so games keep their controllers and player numbers, as when a pad sleeps. After resume, or when the session becomes active again (back from another user or a text console, where logind removes device access), every device is treated as newly connected: grabbed again, G-keys unlocked again, DPI re-applied, and pads whose device reconnected hidden again (whether the xone adapter re-enumerates on resume is checked in ROADMAP M2). When the session becomes inactive, the service does a full release (§5.2 Presses, releases and grabs) without saving a paused state, so another user's games get the controllers back; it then waits quietly, without errors.
- **Pause remapping** does a full release (§5.2 Presses, releases and grabs): games then see the real controller.
- **The paused state is saved**, whether it comes from *Pause remapping* or from the emergency stop: after a service restart, logout or reboot, the service starts paused until the user resumes. The tray icon shows the paused state clearly, so the tray is where the user checks the current status. When the tray icon is hidden or the desktop has no tray (e.g. GNOME without the AppIndicator extension), starting paused shows a desktop notification.
- **Choosing a profile while paused** (tray or GUI) keeps the service paused. The chosen profile applies on resume, and the tray tooltip shows "Paused · <profile>".

**Undo and redo.**
- One history covers every configuration change made in the GUI: button mappings and Global buttons; creating, renaming and deleting presets, profiles and macros; saving a macro's draft; profile contents; settings. Switching the active profile is not a change. Redo is available too.
- One user action is **one step**, including everything it cascades to: undoing the deletion of a preset that switched profiles to No preset and reset buttons restores all of it.
- A continuous edit (dragging a slider, typing in a number or name field) is one step, recorded when the control is released or loses focus.
- Undo (Ctrl+Z) and redo (Ctrl+Shift+Z) follow the focused area: in the macro editor they act on the draft's own history, everywhere else on this one.
- The history is kept by the **service**, which owns the files (§6.5), so it survives the GUI closing. It lives in memory only: a service restart (quit, update, reboot, crash) clears it.
- Exceptions: macro drafts keep their own Undo / Redo (§5.1 Macros); imports and restores are undone with backups instead (§5.1 Backups).
- The history keeps the **last 100** changes.
- **Each undo or redo says what it did:** a short toast names the change ("Undone: Side 3 → Ctrl+C"), and clicking it shows the changed item, since the change can be on another device or tab.
- If an item was changed outside the GUI since (hand edit, import, restore), the newest history step that touches it and **every older step** are dropped, so the remaining history can always be undone in order. The service's state (active profile, pause, the Naga's panel in use; §6.5) isn't configuration and never touches the history, and a quick recording is a new item, so it drops nothing.

**GUI-only rules.** "Remember previous settings when switching *What it does*" and "don't ask again for this shared preset" last for the GUI session only and are never saved.

### 5.3 Later / maybe

- Onboard memory profiles (Naga Trinity): needs reverse-engineering of Synapse's USB protocol; would only support a subset of features (no toggle-turbo, limited macros). Use cases: use without the software (other PCs, anti-cheat).
- Per-app profiles (KDE first).
- Tap-vs-hold, double-tap, layers.
- Text macros.
- Naga 2-button side panel (its buttons need the Razer protocol).
- Asking the Naga which side panel is attached at startup (needs the Razer protocol).
- Keys mapped to stick movement (e.g. WASD → left stick).
- Sony pads and the built-in controllers of handheld PCs (Steam Deck, ROG Ally…): dedicated support after v1. In v1 they only get what the generic path gives, untested, and are seen as Xbox pads while virtualised (§5.2 Controllers).
  - First step: a virtual pad that copies the real model (name, VID:PID, buttons, with the gyro and touchpad nodes passed through) instead of an Xbox 360 pad. It keeps PlayStation button prompts and the gyro; mostly game testing (SDL, Proton, Steam with a Sony id and no hidraw node).
  - Then full emulation through UHID (a complete virtual HID device), for the lightbar, adaptive triggers and haptics that games drive over hidraw.
- A target picker for *Controller* actions on a keyboard or mouse (e.g. a second player on keyboard, §5.2 Controllers).
- Horizontal scrolling and wheel tilt, as inputs and as *Wheel* actions.
- Racing wheels, flight sticks and other controllers without standard gamepad codes: a virtual device that copies their axes and buttons (§5.2 Controllers).
- Quick record and assign: the next button pressed gets the new macro.
- G910 M1–M3 LEDs showing the active preset.
- A *Pause / resume remapping* action on a button. The service keeps reading devices while paused, so the same button could resume.
- Manual player order: reorder the connected controllers in the GUI, which recreates their virtual pads in that order (games see them reconnect, so it's best done before launching a game). In v1, connection order is player order.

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
  3. Write a systemd **user** unit to `~/.config/systemd/user/input-configurator.service`, tied to the graphical session (`WantedBy=` and `PartOf=graphical-session.target`): a text-console or SSH login doesn't start it (no tray, notifications or KWin there), and logging out stops it.
  4. Run `systemctl --user enable --now` on it. "Start remapping when I log in" (Settings, default on) later enables or disables the unit.
  - Later launches: if the service isn't running, the GUI starts it (`systemctl --user start`).
  - Running a downloaded copy when a version is already installed offers to update (if newer) or opens the installed one.
  - `$HOME` is writable on every immutable distro, so no rpm-ostree layering is needed.
  - The service starts with the graphical session, which matches uaccess: device ACLs are only granted to the active local session anyway.
- **Root steps at first run** (`pkexec`), in **one prompt**:
  - the controller helper, always: the download contains it, and installing it up front avoids a root prompt in the middle of a session. The setup dialog says what it does (below). Declining skips only the helper: controllers are still remapped with a visible ghost pad, and the controller view keeps offering it (§5.2 Ghost controller);
  - the udev rule, only if device access doesn't already work (below).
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
  - Root is needed only if the new version changes the udev rule or the helper (one `pkexec` prompt). If the user declines it, the **whole update is cancelled** and nothing is replaced: the GUI, the service and the helper always stay on the same version.
  - **No downgrade from the app.** To roll back: uninstall (keeping the configuration), run the older release's download, then restore the `before-update-<old version>-<new version>.icx` backup from Settings (§5.1 Backups), which is in the older file format and also brings back the app settings. Until then, files in a newer format than the app knows are treated as unreadable (§5.2 Emergency stop and failures).
  - GUI and service check each other's version over IPC; on a mismatch the GUI offers to finish the update instead of misbehaving.
- **Uninstall** (Settings): stop and remove the user unit, the binary copy, the menu entry and its icon, and `$XDG_STATE_HOME/input-configurator/` (unsaved macro drafts and the service's state); remove the udev rule and the helper (pkexec). The configuration, `backups/` included, is kept unless the user asks.
- **Coexistence with InputPlumber:** Bazzite enables InputPlumber, which may already grab controllers. The service detects `inputplumber.service` being active and tells the user, in the controller view, to disable it or leave that controller alone. It never fights for the device.
- SELinux (Fedora-based): a user service run from `$HOME` should be allowed. To verify in M5.

Note: Xbox One pads over **USB** (`xpad`) or the **Xbox Wireless Adapter** (`xone`, verified) create no `hidraw` node. The "game reads around the grab" problem mainly concerns **Bluetooth** and 8BitDo DInput mode.

### 6.4 GUI toolkit

**A pure-Rust toolkit (no WebKit)** (ADR 0002): the GUI is a self-installed binary that must run on Fedora and Bazzite without extra system packages. The UI is rebuilt from the mockups; what must be kept is their feel and UX, not their HTML.
- Candidates: **iced** (MIT; the author's slight preference) and **Slint** (its royalty-free licence requires a visible "Made with Slint" credit; check current terms).
- Chosen by the comparison spike, roadmap item T0, then recorded as ADR T1.

### 6.5 Data model (conceptual)

Files are TOML (ADR 0007); the exact schema is fixed in roadmap item T4. Concepts:

- **Device definition** (shipped with the app, data not code, one file per supported type):
  - its VID:PIDs (several when different connections send the same inputs, §4.2);
  - its kind (controller, mouse or keyboard);
  - USB interface → node role (e.g. Naga: interface 0 = `main`, interface 2 = `side`; G910: interface 0 = `keys`, hidraw interface 1 = `hidpp`);
  - the list of inputs, each with an id, display name, default action (what it emits natively, e.g. F1–F9 or nothing), and position on the SVG drawing;
  - variants (Naga side panels);
  - which device module to load, if any (`logitech_g_keys`, `razer_naga_trinity`).
  - Unknown devices get a generic definition built from their evdev capabilities, one per bus type + vendor + product. It is written as a type file only once the type has a preset, a slot setting or a profile entry (a device plugged in once leaves nothing behind), so its presets keep working while the device is unplugged, and it travels with them in exports (§5.1 Export). When the device connects with inputs the stored definition lacks (e.g. after a kernel update), they are added; inputs are never removed, so no mapping is lost.
- **Input id** = `<role>/<code>`, e.g. `side/KEY_1`, `main/BTN_SIDE`, `hidpp/G1`, `hidpp/MR`, `pad/BTN_SOUTH`. Panel variants prefix the role (`side12/KEY_1`, `side7/KEY_1`). Generic devices use the USB interface as the role (`if2/KEY_1`); roles for other buses are fixed in ROADMAP T7 (§4.2).
- **Preset:**
  - id, name, type;
  - mappings: input id → {action (with its cycle list for a profile or preset cycle), behaviour, interval (fixed or random range), trigger press point};
  - starting DPI stage (optional; none = the mouse's own DPI);
  - `locked` for the built-in No preset and No preset (except Global buttons), which are never written to disk.
- **Profile:** id, name, and entries: slot (type + number) → preset id, or `none-except-global-buttons`. A slot with no entry is on No preset.
- **Device settings** (per slot, §4.2): its slot (type + number), the user's name for it, its Global buttons (input id → the same fields as a preset mapping), and its DPI stages. No serial, USB port path or Bluetooth address is stored in the configuration or exports; the only place one is kept is the service's slot map in `$XDG_RUNTIME_DIR`, which is cleared at logout (§4.2).
- **Macro:** id, name, "allow unsafe" flag, delay mode, fixed delay (value or range), steps (type, value, hold time for taps/clicks, delay after: value or range), and the screen layout it was recorded or created on (if it has absolute positions).
- **Settings:**
  - profile list order and sort mode;
  - quick-record shortcut and "Show a desktop notification when recording starts and stops" (§5.1 Macros);
  - "Start remapping when I log in" (default on) isn't stored: the GUI reads and sets whether the systemd user unit is enabled (§6.3), so a `systemctl --user disable` run by hand shows up too;
  - tray icon option and "Closing the window keeps remapping running in the tray" (§7.10);
  - the recorder options ("Ignore input while this window has focus", record mouse movement, cursor position on clicks);
  - *Show all devices* (§4.2);
  - "Check for updates when the app starts" (§6.3);
  - "Notify on profile switch" and "Notify on DPI change" (§5.2 Profiles and state).
- **State** (`$XDG_STATE_HOME/input-configurator/state.toml`, outside the watched configuration folder): the last active profile, paused or not (§5.2 Profiles and state), and per slot the Naga's panel in use (§5.2 Naga side panels) and whether the pointer speed hint was shown. Only the service writes it. It isn't watched, exported or part of the undo history, and if it can't be read the service starts paused (§5.2 Emergency stop and failures). Keeping it out of the configuration means a profile switch, a pause or a panel swap never rewrites a configuration file.
- **Storage:** TOML files under `~/.config/input-configurator/` (one per preset, profile, macro, slot with device settings, and generic type, plus `settings.toml`). Each item's file is named by its id, in a folder per kind (and per type for presets), e.g. `presets/<type>/<id>.toml`, so *Reset* can keep a broken file's id and type (§5.2 Emergency stop and failures); the exact layout is fixed in ROADMAP T4.
  - Export: a single `.icx` file, which is a TOML document bundling the chosen items. A full backup also carries the active profile and the profile order (§5.1 Backups).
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
    - Next to the drawing, a **Changed buttons** list shows every input with a changed mapping (§5.2 Default action) in the current preset, plus the Global buttons; clicking one selects it. On a device with a generic drawing, inputs that aren't drawn are reached with press to find, and this list is the main way back to them.
2. **Press to find:** pressing a physical button highlights it in the UI and opens its settings. Its action still fires as usual, except profile switch, device-preset and DPI actions: they would change what the editor shows while the user inspects the button, so the live feedback strip only says what they would do ("M1 → would switch to Ember Knights"). For other actions, the strip shows what they did.
    - It only reacts to the device selected in the Devices tab. Buttons of other devices, controllers included, don't trigger it.
    - It works only while the GUI window has focus, outside text fields and dialogs.
    - **Keyboard keys belong to press to find while the device drawing has focus** (the default in the Devices tab; clicking the drawing gives it focus back): every key of the selected device pressed without Ctrl goes to press to find, and the GUI does nothing else with it, so that device's Tab, Space, Enter, Escape and arrow keys don't navigate there. Keys of other devices work normally (navigation, Escape), as their physical keys. Elsewhere (lists, fields, dialogs), the keyboard works normally and keys don't trigger press to find. Buttons of mice and controllers aren't affected by this.
    - While the drawing has focus, the GUI ignores the key events the desktop sends it and uses the service's stream of physical keys (§6.2). A key is a GUI shortcut only when a physical Ctrl is held, so a key remapped to Ctrl+Z doesn't undo. When the selected device has no keyboard node (e.g. a controller), the drawing doesn't take keys, and the keyboard works normally.
    - A key pressed while Ctrl is held is a GUI shortcut (Ctrl+Z, Ctrl+A…), not press to find. The shortcuts that work while the drawing has focus all use Ctrl. Settings lists them, read-only, with a note that keys pressed together with Ctrl don't trigger press to find.
    - Left and right clicks and pointer motion never trigger it: a mouse's left or right button is selected by clicking it on the drawing.
3. **Plain language:** "Toggle", "Repeat while held", not "EV_KEY 0x110".
4. **Button changes apply instantly**, with undo. Exception: macros are edited as a draft, with explicit Save / Undo.
5. **Switching "what it does" never loses work:** going from *Key (Ctrl+F)* to *Macro* and back to *Key* restores *Ctrl+F*. The same goes for the behaviour, e.g. a macro's "Loop until pressed again". This memory lives for the session and isn't saved to disk.
6. **Listening states are unmistakable:** while a key field is capturing, it turns red with a blinking red dot (no text, so nothing overlaps). It shows held modifiers live ("Ctrl + Shift + …") and has a Cancel button. The device's "press to select" indicator also switches off visibly.
7. **Pause remapping** (tray / title bar): all devices go back to hardware defaults until resumed. This is separate from the emergency stop.
8. **Safe by default:** the emergency combo is always shown in the UI. No confirmation is asked for mappings that disable keys: the emergency stop works on physical keys whatever the mapping, and No preset is one click away.
9. **Nothing that isn't remapping** (+DPI).
10. **Tray: owned by the service** (ADR 0003), not the GUI (StatusNotifierItem over the D-Bus session bus, no GUI libraries). It is available whenever the service runs, so pause / resume, profile switching and "resume after emergency stop" never need the GUI. Tray menu: profiles, pause / resume, record macro (quick record, §5.1 Macros), open, quit. The tray's *Open* launches the GUI. Option: show or hide the tray icon.
    - **Left click** opens the menu. *More profiles…* opens the GUI on the Profiles tab.
    - **Icon states:** normal, paused, recording (a macro recording runs, §5.1 Macros) and error (a file couldn't be read, or device access is missing), which goes back to normal as soon as the cause is fixed. The tooltip shows the active profile and the state.
    - **Closing the GUI window** follows the setting **"Closing the window keeps remapping running in the tray"** (default on). Checked: the GUI quits, the service keeps running, and remapping stays active until *Quit* in the tray menu. Unchecked: closing the window also stops the service, as *Quit* does: remapping stops and the tray icon disappears.
    - The setting applies whether the tray icon is shown or hidden. With the icon hidden and the setting checked, remapping keeps running with nothing visible: the user chose that. The mockup greys the setting out when the icon is hidden; v4 must not.
    - There is no "Start minimized in the tray": the GUI never starts by itself.
    - The tray's **Quit** stops the service and the GUI (if open), with no confirmation: a clean exit, so everything is released and devices are restored as on any exit. The service starts again at the next login **only if "Start remapping when I log in" is enabled** (Settings), and whenever the GUI is opened.
11. **Language:** the UI is in **English** in v1. All UI texts are kept in one place so translations can be added after v1 without code changes.
12. **Opening the GUI starts the service** if it isn't running (e.g. after *Quit*), so the app never shows a GUI with nothing behind it.
    - **Only one GUI runs at a time:** launching it again brings the open window to the front.
    - **When the service isn't usable** (stopped, crashed, can't start, lacks device access, or runs another version), the GUI shows a banner saying so, with *Start* (or *Finish update*, §6.3) and *Show details*. Nothing in the GUI pretends to work meanwhile.
