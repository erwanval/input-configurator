# Hardware spikes

Throwaway Python scripts (python-evdev) that test the risky assumptions in `SPEC.md` on the real hardware before committing to an architecture. Not part of the app. The kernel interfaces (evdev, uinput, hidraw) are the same ones the Rust app will use.

Safety rules followed by every script:
- Read-only probes never grab anything.
- Grabs are limited to one node, have a hard timeout, stop on **Pause**, and are released on exit. The kernel also releases a grab if the process dies.
- Device state changes (G910 G-key software mode) are undone on exit, and reset on replug anyway.

Logs go to `spikes/logs/`, which is git-ignored because it may contain keystrokes.

## Test machine

The reference test machine described in `AGENTS.md`. At the time of these spikes: Nobara 44, kernel 7.3.1, KDE Plasma 6.7.5 (Wayland).

## Results (2026-11-21)

### Permissions
- **The desktop user (not in the `input` group)** already has rw ACLs on the Naga/G910 evdev nodes, their hidraw nodes and `/dev/uinput`. These come from rules that other installed packages happen to ship, not from a generic rule (rechecked 2026-11-27): the Naga and G910 nodes from OpenRGB's `60-openrgb.rules` (every `046d:*` device, and the Naga by its VID:PID), `/dev/uinput` from Steam's `60-steam-input.rules` (`static_node=uinput`). `60-inputplumber-uaccess.rules` only covers Valve and Sony hidraw nodes.
  - On other distros, the app must install its own udev rule (uaccess on the supported devices' event/hidraw nodes + uinput).
  - That's the user-service model of ADR 0008, so no root daemon is needed for keyboard/mouse.
- **Nodes created through uinput** are `root:input 0660` **without** a user ACL, so the user can't read back their own virtual keyboard. That doesn't matter: the app never needs to.
- **Exception: joystick nodes.** systemd's `70-uaccess.rules` tags `ID_INPUT_JOYSTICK` devices with uaccess, so a virtual controller *will* be readable by games running as the user. This is required for controller output. Confirmed in the controller spike (below).

### Razer Naga Trinity (`1532:0067`) — `probe.py`, `naga_remap.py`
| USB interface | evdev name | What it emits |
|---|---|---|
| input0 | "Razer Razer Naga Trinity" | left, right, **BTN_MIDDLE (wheel click)**, BTN_SIDE, BTN_EXTRA, wheel (REL_WHEEL + hi-res), motion |
| **input2** | "Razer Razer Naga Trinity" | **side panel 1–12 → KEY_1 … KEY_EQUAL** (scan codes 0x7001e…0x7002e) |
| input1 | "Razer Razer Naga Trinity **Keyboard**" (+ an ABS_MISC node) | nothing observed |

- ⚠️ **Name matching would grab the wrong node.** The node *named* "Keyboard" is not the side panel. The app must match **VID:PID + USB interface** (the `phys` suffix `/inputN`).
- The two buttons behind the wheel arrive as **BTN_SIDE / BTN_EXTRA** (mouse buttons 4/5). They're remappable, and "DPI up/down" becomes an app action.
- Wheel click = BTN_MIDDLE on input0 (confirmed on a second run).
- **Grab + remap works:**
  - Grabbing only input2, remapping side 1/2 → volume up/down, and passing 3–12 through worked.
  - The keyboard was unaffected: the G910's `1` key still typed normally while the side panel was grabbed.
  - Added latency (Python, from the kernel input timestamp to the uinput write): **median 59 µs, p95 97 µs, max 112 µs** over 48 events. That's far below the 1 ms budget; Rust will be lower.

#### Side-panel swaps — `naga_panels.py`
- **The mouse reports swaps by itself** on hidraw **iface 1**, as report `05 0e <panel>`:
  - `00` = panel removed;
  - `01` = 2-button panel (confirmed);
  - `02` = 7-button panel;
  - `03` = 12-button panel.
  - Nothing appears on evdev.
- **The signal bounces while a panel is being attached:** `01`/`02` alternated for about 10 s while the 2-button panel went on. The app must debounce, e.g. accept a state that holds for about 1 s.
- **No report at startup:** the current panel is unknown until the first swap. Options:
  - remember the last known panel;
  - infer it from keys (KEY_8 … KEY_EQUAL ⇒ 12-button panel);
  - find the Razer query command (would need a Synapse USB capture; later).
- **7-button panel:** sends KEY_1 … KEY_7 on the same side-panel node (input2). The printed label N sends KEY_N. Ring layout, clockwise from the left: 1, 2, 3 (top), 7, 6 (right), 5, 4. The centre disc is not a button.
- **2-button panel:** its buttons emit **nothing at all**. That was checked twice: no evdev event, no hidraw report on any interface, and no change in the raw button byte, including the 3 padding bits. The panel itself is detected (`01`). Making them work would need the Razer protocol (firmware key assignment), so it's out of v1.
- iface 0 hidraw "vendor" bytes (1–2) are just a low-resolution copy of X/Y motion: useless.

### Logitech G910 (`046d:c335`) — `g910_features.py`, `probe.py`
- HID++ 2.0 (protocol 4.2) on **hidraw, USB interface 1**. The driver is `hid-generic`, so no kernel driver competes.
- Feature table: **GKEY 0x8010 @ index 8**, **MKEYS 0x8020 @ 9**, **MR 0x8030 @ 10**, plus PerKeyLighting 0x8080, ColorLedEffects 0x8070, ReportRate 0x8060, DisableKeysByUsage 0x4522, etc.
- **G-key unlock**: GKEY function 2 with param `01` (`11 ff 08 2e 01 …`). After it:
  - G1–G9 send **no** F1–F9 on evdev.
  - They report as HID++ notifications `11 ff 08 00 <bitmask lo> <bitmask hi>` (G1 = bit 0 … G9 = bit 8).
  - Param `00` restores hardware mode.
- **M1–M3** report as `11 ff 09 00 <bitmask>` and **MR** as `11 ff 0a 00 <0|1>`, with no unlock needed.
- Conclusion: the G910 needs a small device module: unlock G-keys, then read HID++ notifications from hidraw. **Feasible.**

### Absolute cursor on KDE Wayland — `abs_pointer.py`, `kwin_cursor.py`
- **Replay:** a uinput absolute pointer (ABS_X/ABS_Y over 0..3839 × 0..1079 + buttons) is mapped by KWin onto the **whole multi-monitor layout**. 5 targets across both screens landed with **0 px error**.
  - The app must size the axis range to the current layout and recreate the device when screens change.
- **Recording:** a KWin script reads `workspace.cursorPos` (≈24 ms round trip).
  - `print()` output is not logged; `console.info()` goes to the *system* journal.
  - The spike reads the journal. The real app should have the script call back over D-Bus (`callDBus`) instead.
- Conclusion: absolute positions in macros are **feasible on KDE**. Other desktops would need their own mechanism (later).

### Xbox One controller via Xbox Wireless Adapter — `pad_test.py`
- `xone` driver (`xone-gip-gamepad`), evdev "Microsoft Xbox Controller" `045e:02ea`, `phys=gip0.0/input0`, plus a `js` node. **No hidraw node**, so games can't read around the grab. User already has an rw ACL (joystick uaccess rule).
- Capabilities: A/B/X/Y, LB/RB, View/Menu/Xbox, stick clicks; sticks ±32768, triggers 0–1023 (ABS_Z/ABS_RZ), d-pad as HAT0; force feedback (rumble).
- **Virtual pad works in a Proton game (Ember Knights, Steam Input disabled):**
  - Grabbing the real pad and re-emitting through a uinput "Microsoft X-Box 360 pad" (`045e:028e`), with the real pad's axis ranges copied, worked.
  - All inputs behaved normally.
  - **Turbo on A** (repeat while held) and **toggle-repeat on RB** worked: 294 repeated presses were emitted.
  - The virtual node gets a user ACL automatically (joystick uaccess), so no extra rule is needed.
- **Ghost controller:**
  - Steam and Proton (`winedevice.exe`) open **both** the grabbed real pad and the virtual one. The real pad stays silent.
  - In Ember Knights this was harmless: players join by pressing a button, so the silent pad never joins.
  - **Risk remains for games that auto-assign player 1** to the first controller they enumerate. Fixing this needs either:
    - hiding the real node, which needs root (see `docs/research/engine-comparison.md` §2); or
    - a per-game SDL hint `SDL_GAMECONTROLLER_IGNORE_DEVICES=0x045e/0x02ea` (unverified under Proton).
- Proton opened the devices, closed them about 3 s later, then reopened them, all during a single launch. This is normal startup behaviour; the app must tolerate it.
- Not tested: rumble forwarding (FF from the virtual pad back to the real one); a game that auto-assigns player 1.
- Turbo rate: the game gives no visual cue fast enough to check 10/s. 100 ms may be faster than some games accept, which confirms the rate must be configurable per button (already in the spec).

### Device identity (sysfs `uniq`)
Checked 2026-11-21 and 2026-11-22. Serial values are not recorded here; only whether they can identify a unit. Since ADR 0009 the app stores no serial: `uniq` is only used in memory, to send a pad waking from sleep back to its slot.
- **Naga Trinity:** `00000000001A` on every node. A placeholder shared by the model, not usable as a serial.
- **G910:** a non-placeholder value. Unique per unit: unverified (one unit only).
- **Logitech wireless keyboard (`046d:4023`) and mouse (`046d:4091`):** `00-00-00-00`, a placeholder.
- **Xbox pad (xone):** a real per-unit value, unchanged after a power cycle and after moving the adapter to another USB port (2026-11-22). `phys` stays `gip0.0`: it identifies the adapter slot, not the pad. Two identical pads: supported in theory, untested (no second identical pad); whether their serials differ may depend on the brand.
- **KDE pointer settings** are stored per device in `~/.config/kcminputrc`, in sections keyed by vendor, product (in decimal) and name, with no bus, e.g. `[Libinput][5426][103][Razer Razer Naga Trinity]` (5426 = 0x1532, 103 = 0x67). See ADR 0005.

### Install and system facts (spike T0, 2026-11-27)
Checked with the T0 builds (`spikes/t0/README.md`) on the reference machine and on a Bazzite 42 VM (KDE, glibc 2.41, SELinux enforcing).
- **Bazzite: `/usr/local` is a symlink to `/var/usrlocal`.** It is writable and survives reboots (that it survives an OS update is still M5's check). A program that compares its own path with `/usr/local/...` sees the `/var/usrlocal/...` path instead: the helper's first no-downgrade check missed this.
- **SELinux:** after the root step's `restorecon`, the files get the expected labels: helper `usr_t`, units `systemd_unit_file_t`, udev rule `udev_rules_t`, `modules-load.d` entry `etc_t`. The socket-activated helper ran with no AVC denial, and the user service ran from `$HOME`.
- **Access after the rule is installed:** on the VM the user got ACLs on `/dev/uinput` and the input event nodes at once (`udevadm trigger`, no replug).
- **Running a downloaded program from Dolphin:**
  - With KDE's default settings, double-clicking a program that isn't executable (as a browser saves it) asks "Would you like to launch this file?". *Launch* sets its executable bit and runs it. A program extracted from a `.tar.gz` gets the same question.
  - Dolphin's "open executables" setting (`~/.config/kiorc`, `[Executable scripts] behaviourOnLaunch=open`) instead shows "Choose Application" for both. The reference machine has this setting.
- **Test VM:** with Secure Boot on, Bazzite stops at a `grub>` prompt ("bad shim signature") until Universal Blue's key is enrolled (MOK). The test VM runs without Secure Boot.

### Device discovery (`--list`, ROADMAP M0, 2026-11-28)
Read from udev and sysfs by `input-configurator-service --list`, which opens no node except to check access. Grouping and roles follow ADR 0018 and its 2026-11-28 amendment.
- **Xbox pad over xone:** evdev bus type **`0x0006` (`BUS_VIRTUAL`)**, though its sysfs path is under the adapter (`…/1-5.3.2:1.0/gip0/gip0.0/input/…`), not `/devices/virtual/`. The adapter's GIP bus is the `xone-gip` subsystem. Capabilities: 11 buttons; `ABS_X Y Z RX RY RZ HAT0X HAT0Y` (sticks ±32768 with fuzz 16 and flat 128, triggers 0–1023, d-pad −1…1); version `0x0511`; force feedback `FF_RUMBLE`, `FF_PERIODIC` (square, triangle, sine) and `FF_GAIN`. Which physical buttons send `BTN_NORTH` and `BTN_WEST` still needs presses (ROADMAP M2).
- **Naga Trinity:** interface 0 is classified mouse only (5 buttons, `REL_X Y WHEEL WHEEL_HI_RES`). Interface 1's two siblings: the "Keyboard" node is keyboard + keys (with `REL_HWHEEL` and `ABS_VOLUME`), the other has only `ABS_MISC` and **no udev class at all**. Interface 2 (side panel) is keyboard + keys and **declares Ctrl, Alt and Backspace**, like every node classified keyboard here.
- **G910:** both evdev nodes (interfaces 0 and 1) are keyboard + keys and declare Ctrl, Alt and Backspace (163 and 152 key codes). Which node *sends* them: next section.
- **Logitech receiver (`046d:c534`):** the paired mouse (`4091`) and keyboard (`4023`) are each one device with their own ids, both on the receiver's interface 1 (`phys` `…/input1:2` and `…/input1:1`); the receiver itself has only hidraw nodes, so it isn't listed. The paired mouse is classified mouse + keys.
- **`inputN` follows connection order** (checked in the Nobara VM with simulated devices, ROADMAP M0 step 3): the input core numbers `inputN` in the order devices are created and never reuses a number (two Nagas got `input6–9` and `input10–13`; after removing the first, a G910 got `input14–15` and the recreated Naga `input16–19`). `eventN` numbers, by contrast, are reused (the G910 took the freed `event5`). Slot ties at service start (SPEC §4.2 rule 4) can rely on it.

### Emergency stop on hardware (`--test-grab`, ROADMAP M0, 2026-11-28)
Checked by the author with `input-configurator-service --test-grab`, which grabs one node, passes it through to "<device> (Input Configurator)" and reads every keyboard for the emergency stop.
- **G910 with more than 6 keys held:** with 7–8 letters held, Ctrl and Alt still arrive on interface 0 (`keys`), and Backspace arrives on interface 1 (`extra`). Modifiers don't count toward the 6-key report; keys beyond it go to interface 1. So the combo can span both nodes of one keyboard (SPEC §5.2: the combo is checked per device). Which node the letters themselves went to wasn't noted.
- **Grabs and pass-through:** G910 interface 0 and 1, Naga side panel (interface 2) and Naga pointer (interface 0) were each grabbed and passed through, then released by the emergency stop, Pause or the 60 s timeout, with no key stuck. Text typed through the virtual device came out in the AZERTY layout (the service passes key codes; the desktop applies the layout). The pointer felt the same through the virtual device.
- **The stop from another device:** holding the combo on the G910 released the Naga side panel's grab.
- **The combo on a keyboard that isn't grabbed**, held 2 s: Firefox (in a text field) and Kate do nothing and erase nothing. Konsole does nothing at an empty prompt; with text on the command line, each auto-repeat erases one word (a terminal's normal handling of Ctrl+Alt+Backspace), so 2 s clear the line.
- **A security key's keyboard interface** (one-time passwords typed as keys) has no access for the user without the app's own udev rule, so it isn't read for the emergency stop yet.

### Virtual devices in the test VMs (ROADMAP M1, 2026-11-29)
Measured in the Nobara KDE and Bazzite KDE VMs (Plasma 6 Wayland) with `ic-sim settle`, which creates a uinput device with the service's fixed full capability set, and with the `remap` and `virtual-devices` scenarios.
- **When KWin starts reading a new uinput device:** KWin's `deviceAdded` D-Bus signal (sent once libinput has opened the node) comes **1.2–3.4 ms after udev has finished processing the device's event node**, on both. udev's own processing differs a lot: creation to KWin's signal took 23–49 ms on Nobara (median 28–29 ms, 70 runs) and **375–458 ms on Bazzite** (median about 400 ms, 100 runs), where udev took about 380 ms on the event node alone. So a fixed delay would be wrong somewhere; the service waits for udev's database entry of the event node (written just before udev tells libinput), then 50 ms. Creating the device itself takes 12–23 ms (the full key set).
- **KWin's open files can't be read**: `kwin_wayland` has a file capability, so `/proc/<pid>/fd` belongs to root. The D-Bus signal is what tells when KWin opened a device.
- **Classification:** a virtual device with the fixed full set (keys, mouse buttons, relative axes, LEDs) gets `ID_INPUT=1`, `ID_INPUT_KEY=1`, `ID_INPUT_KEYBOARD=1`, `ID_INPUT_MOUSE=1` and nothing else (no joystick, tablet, touchpad); KWin sees it as `keyboard`, `alphaNumericKeyboard` and `pointer`, not a touchpad, tablet or touch device. The same for the G910's and the Naga's virtual devices, as expected with one capability set.
- **LEDs on a grabbed keyboard:** KWin's LED writes to a grabbed node are ignored (the kernel's `input_inject_event` drops writes from a reader that doesn't hold the grab), so after Caps Lock on a grabbed simulated G910 its LED changes only through the service's forwarding from the virtual device, which works.

### Suspend and session switches in the test VM (ROADMAP M1 step 5, 2026-11-29)
Checked by hand in the Nobara KDE VM (`pkexec systemctl suspend`, woken from the host with a key press; `pkexec chvt`).
- **The VM suspends to idle** although its domain disables S3, and **its monotonic clock keeps counting while asleep**. systemd's watchdog therefore found the service 18 s late on resume and killed it at once. The service now raises its own watchdog timeout (`WATCHDOG_USEC`) before releasing its suspend delay lock and sets 5 s back on resume; after that, no kill. Real hardware with S3 stops the monotonic clock, but suspend-to-idle may not.
- **Around resume the session is inactive for about 180 ms** (the kernel switches the virtual terminal), which would cost a full release; inactive periods under 1 s are now ignored. A switch to a text console (`chvt 3`) makes the session inactive for as long as it lasts, and back.
- `PrepareForSleep(true)` arrives before suspend and the delay lock holds suspend until the service has released what it held; `PrepareForSleep(false)` after resume.
- **The VM doesn't wake by itself** from an RTC alarm (`/sys/class/rtc/rtc0/wakealarm`), so suspend can't run in an unattended scenario: the host must send a key.
- **Destroying a uinput device** (with the service's full capability set) takes 53–70 ms on Bazzite (15 runs, `ic-sim settle`), enough for two devices to overrun the emergency stop's 200 ms; the stop now destroys them after its deadline's release.
- **Notifications** reach Plasma's notification server (`Notify` seen with `dbus-monitor`) for the emergency stop and for a profile switch from a button.

### Latency, turbo timing and footprint in the test VM (ROADMAP M1 step 7, 2026-11-29)
Measured in the Nobara KDE VM with the release build of the service (simulated devices), `config-remap` fixture.
- **Added latency** (an event's kernel timestamp to the service's first uinput write for it, as `status` reports it): over 2,000 events from 500 taps of a remapped key, median **43 µs**, 99th percentile 156 µs, maximum 647 µs. The target is < 1 ms (`SPEC.md` §6.1).
- **Turbo at 100 ms**, held 60 s (`ic-sim watch --times on`, kernel timestamps of the virtual device's events): 601 presses over 60.000 s, mean period **100.000 ms**, standard deviation 0.055 ms, every period between 99.3 and 100.7 ms; each press held 49.9 ms on average (the last one cut short by the release). No drift.
- **Idle footprint** with two devices remapped: **6.6 MB** resident (peak the same), 2 clock ticks of CPU in 60 s (about 0.03 %), 8 threads.

### Remapping on hardware (ROADMAP M1 checklist, 2026-11-29)
Checked by the author with the release build run in a terminal and `crates/sim/fixtures/config-checklist/`.
- **Naga side panel** (12-button): a shortcut (Ctrl+C), turbo and toggle-turbo on Space, toggle on T and a disabled key all work; the pointer, its buttons and the wheel stay as they were (only the side panel's node is grabbed). A toggle holds the key like a finger would, so the desktop's own key repeat applies: one character, the repeat delay, then fast repeats.
- **G910 keys node:** typing (AZERTY, accents) passes through unchanged, the Caps Lock LED follows (forwarded from the virtual keyboard), F10 sends Mute.
- **Added latency** on the author's machine: **median 48 µs, 99th percentile 125 µs, maximum 179 µs** over 1,534 events.
- The emergency stop pauses with its notification; F12 switches profile from a button, with its notification; the profile survives a restart; unplugging and replugging the Naga brings its preset back.
- **KDE's per-device settings** for the Naga's virtual device are kept under `[Libinput][5426][103][Razer Naga Trinity (Input Configurator)]` in `kcminputrc` (vendor 0x1532, product 0x0067, and the virtual device's own name), apart from the real mouse's section.
- The security key's keyboard node (no access without the app's udev rule) is skipped with a "permission denied" line, as before.

## Not verified yet
Each item names the roadmap item that will check it.
- **Root helper** on the xone pad: hide and restore, programs that already had it open drop it, logind behaviour on a session change, crash cases, reconnect while hidden, a new pad of a type that has virtual pads created hidden from the start (ROADMAP M2, controller helper spike).
- **Ghost controller** in a game that gives player 1 to the first pad it finds, to confirm the helper fixes it. Needs such a game (ROADMAP M2).
- **Rumble forwarding** from the virtual pad to the real one (ROADMAP M2).
- **Xbox Wireless Adapter after suspend:** whether it re-enumerates on resume, so its pads reconnect (ROADMAP M2).
- **Naga DPI** over the Razer protocol, with its allowed range and step (ROADMAP M2, DPI spike).
- **G910 G-keys in hardware mode:** whether G1–G9 send `MSC_SCAN` values different from the real F1–F9 keys, so press to find can tell them apart under No preset (ROADMAP M2).
- **Xbox pad over a USB cable** (`xpad`): its VID:PID and `uniq`, compared with the same pad over the adapter (ROADMAP M2).
- Optional: Ember Knights' usable turbo rate on X (attack) (ROADMAP M2).
- **Virtual pad creation order vs player order:** that games number virtual pads in the order they are created, for a game already running and for one started afterwards (`eventN` numbers are reused; each game library enumerates its own way: by sysfs path as text, physical pads would come before `/devices/virtual/` ones) (ROADMAP M2, ADR 0009).
- **G910 mode change with a G-key held:** what the keyboard sends when the G-key mode changes while a G-key is held, in both directions (ROADMAP M2).
- **Udev properties of xone pads:** which carry the adapter's `045e:02fe` and which the pad's `045e:02ea` (ROADMAP M2).
- **Helper hide rules across a session switch:** that the pad's ACL stays removed after a VT switch, also on Bazzite with InputPlumber (ROADMAP M2).
- **ACLs after the access rule is installed or removed:** whether `/dev/uinput` and the input nodes get or lose their ACL without a replug (ROADMAP M5).
- **Steam Input on** with the real pad hidden by the helper: whether games then work through Steam Input wrapping our virtual pad, or Steam Input must stay off (ROADMAP M2).
- **Suspend and resume on hardware** (the service releases what it holds before suspend and keeps running after): checked only in the test VM; the reference machine doesn't resume reliably for reasons outside the app (ROADMAP M1, to retry once that's fixed).
- **Absolute cursor with display scaling** other than 100 %: that KWin's logical coordinates match the absolute pointer's range (ROADMAP M3).
- **Naga side panel:** querying the attached panel at startup, and the 2-button panel's buttons. Both need the Razer protocol (ROADMAP, After v1).
- **8BitDo Ultimate 2**, once on hand: evdev nodes and codes in each connection mode (2.4 GHz dongle XInput, D-Input, Bluetooth, wired), whether the back paddles emit separate events in each, and which VID:PID it reports in each mode (reportedly `045e:028e` in XInput, the same as our virtual pad) (ROADMAP, After v1).
- **Steam Controller (newer model)**, once on hand: kernel driver and evdev nodes, hidraw use by Steam, back buttons, trackpad and gyro events, behaviour without the Steam client (ROADMAP, After v1).
