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
- **Wheel tilt** (evtest on input0 and both input1 nodes, tilting right first, then left, several times each): only input0 reports, with ordinary wheel steps: `REL_WHEEL` ±1 plus `REL_WHEEL_HI_RES` ±120, repeated about every 20 ms while tilted. Right gave +1 (up) and left −1 (down) in this run; only three bursts were captured for several tilts, so the direction and whether a short tilt sends anything are not settled. The input1 nodes stayed silent. Same codes as turning the wheel, so the app can't tell tilt from rotation.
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
- **M1–M3** report as `11 ff 09 00 <bitmask>` and **MR** as `11 ff 0a 00 <0|1>`, **only while the G-keys are unlocked** (software mode). In hardware mode they send nothing on HID++ (checked by the author on 2026-12-03 with `g910_mr.py`, read-only, the service stopped: 0 reports for several MR and M1 presses). Earlier notes said no unlock was needed; that was wrong.
- Conclusion: the G910 needs a small device module: unlock G-keys, then read HID++ notifications from hidraw. **Feasible.**

### Absolute cursor on KDE Wayland — `abs_pointer.py`, `kwin_cursor.py`
- **Replay:** a uinput absolute pointer (ABS_X/ABS_Y over 0..3839 × 0..1079 + buttons) is mapped by KWin onto the **whole multi-monitor layout**. 5 targets across both screens landed with **0 px error**.
  - The app must size the axis range to the current layout and recreate the device when screens change.
- **Recording:** a KWin script reads `workspace.cursorPos` (≈24 ms round trip).
  - `print()` output is not logged; `console.info()` goes to the *system* journal.
  - The spike reads the journal. The real app should have the script call back over D-Bus (`callDBus`) instead.
- Conclusion: absolute positions in macros are **feasible on KDE**. Other desktops would need their own mechanism (later).
- **The service's KWin bridge** (ADR 0017), checked in the Nobara KDE, Bazzite KDE and Fedora KDE test VMs (Plasma 6, scenario `kwin-bridge`, ROADMAP M3):
  - KWin 6 has every name the generated script uses: `workspace.screens` (each output's `geometry` and `devicePixelRatio`), `workspace.cursorPos`, `workspace.screensChanged`, `workspace.virtualScreenGeometryChanged`. Loading goes through `org.kde.kwin.Scripting.loadScript(path, name)`, then `run()` on `/Scripting/Script<id>` (interface `org.kde.kwin.Script`); `unloadScript(name)` and `isScriptLoaded(name)` work over D-Bus.
  - A `callDBus` whose reply the service holds for 20 s still gets its callback: the long poll kept going for 45 s with no reload.
  - A cursor read through the bridge took about 1.4 ms (Nobara), 1.5 ms (Bazzite) and 1.1 ms (Fedora KDE) per call, including starting the CLI that asks for it.
  - **At 150 % the layout and the positions are in logical pixels:** a 1280×800 screen became 853×533; the absolute pointer, made again for that range, put the cursor at the exact logical pixels asked (100,150 and 400,300), as at 100 %. Switching the scale keeps the cursor on the same physical spot, so its logical position changes (400,300 at 150 % is 600,450 at 100 %).
  - udev tags the absolute pointer (`ABS_X`/`ABS_Y`, left/right/middle buttons) `ID_INPUT_MOUSE` only; KWin sees it as a pointer, not a tablet or touch device.
- **On the reference machine** (ROADMAP M3 checklist, two 1920×1080 screens at 100 %): a recorded click with a position on the right screen put the cursor there on the desktop. **In a game** the click happened (it attacked) but the cursor didn't move to that spot: it stayed where it was. Likely cause, not verified: the game captures the pointer (locked, or confined to its window), and KWin doesn't move a captured pointer to a point outside what the game allows. Recorded relative moves covered the same distance in the game as on the desktop.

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

### Device facts for the device modules (ROADMAP M2 step 1, 2026-12-01)
Checked by the author on the reference machine with `naga_dpi.py`, `g910_gkeys.py` and `pad_test.py`, and read from udev.
- **Naga DPI over the Razer protocol** (`naga_dpi.py`; protocol from OpenRazer's driver, `razercommon.h` and `razerchromacommon.c`):
  - A 90-byte report sent as a HID feature report on **USB interface 0's hidraw node** (its report descriptor declares a 90-byte vendor feature report, usage page `0xff00`, no report id), read back with a get-feature request about 1 ms later. Get DPI: class `0x04`, command `0x85`, data size 7, argument 0 = storage; the reply carries X and Y as big-endian 16-bit values in arguments 1–4. Set DPI: class `0x04`, command `0x05`, data size 7, arguments storage, X, Y.
  - **Transaction id `0x3f`** answers. OpenRazer's driver uses `0xff` for this mouse's DPI commands, and OpenRGB's lighting replies seen on it carry `0x3f`.
  - **The mouse can stop answering until it's replugged:** before the author's checklist, every request timed out in the kernel (5 s, the set-feature request never completed), with any transaction id and any command, while a get-feature request still returned a stale reply. The first request sent that day used transaction id `0xff`; whether that caused it isn't known. A request can therefore block for 5 s.
  - **`NOSTORE` (storage `0x00`) is volatile:** setting 800 from 8000 slowed the pointer at once, the stored value (read with storage `0x01`) stayed 8000, and a replug gave the mouse its own 8000 back. OpenRazer's own set command always sends `0x01`, i.e. the stored value; the app never does.
  - **Range and step:** every value written between 100 and 30,000 read back unchanged, including 125, 175, 860, 16,050 and 30,000. The mouse doesn't clamp or round; the sensor's rated maximum is 16,000. Below 100 wasn't tried.
- **G910 G-keys in hardware mode:** G1–G9 send exactly the same events as F1–F9 on the same node (interface 0): `MSC_SCAN` `0x7003a`…`0x70042` and `KEY_F1`…`KEY_F9`. The service can't tell them apart, so press to find on G1 under No preset selects F1 (`SPEC.md` §5.2 Default action).
- **G910 mode change with a G-key held** (`g910_gkeys.py mode-change`, G1 held across each change): nothing stays stuck in either direction, because the keyboard ends the held key itself.
  - Hardware to software mode: with the unlock's reply, interface 0 sends the release of `KEY_F1`, and the G-key report says no G-key is held. G1, still held, isn't reported as pressed; its later release sends one more empty G-key report.
  - Software to hardware mode: with the lock's reply, the G-key report says no G-key is held, and no `KEY_F1` press arrives on evdev; the later release of G1 sends nothing.
  - After each mode change the keyboard also reports the state of M1–M3 (`0x8020`) and MR (`0x8030`), all released.
  - Once, in an earlier run, an unlock request sent while G1 was held got no reply within 1 s; the lock request right after was answered. It didn't happen again, so the service retries a request that isn't answered.
- **Xbox pad button codes:** over the adapter and over a USB cable, A sends `BTN_SOUTH` (0x130), B `BTN_EAST` (0x131), **X `BTN_NORTH` (0x133)** and **Y `BTN_WEST` (0x134)**, as xpad does (`BTN_X` and `BTN_Y` are the same codes), so the pad's roles match the Xbox 360 identity's labels.
- **The pad over a USB cable** on the reference machine is handled by xone too, not `xpad`: the same `045e:02ea`, bus `0x0006`, version `0x0511`, name, buttons, axis ranges (sticks ±32768 with fuzz 16 and flat 128, triggers 0–1023) and force feedback, a non-placeholder `uniq`, with `phys` `gip1.0/input0` (a second GIP bus) instead of the adapter's `gip0.0/input0`. Plugging the cable in while the adapter was connected was enough. With `xpad` (a distro without xone): not checked.
- **Udev properties of an xone pad:** the pad's own ids (`045e:02ea`) are only on its input device (`PRODUCT=6/45e/2ea/511` and the sysfs `id/` attributes, `ATTRS{id/vendor}` and `ATTRS{id/product}` in a rule). `ID_VENDOR_ID`, `ID_MODEL_ID`, `ID_USB_VENDOR_ID` and `ID_USB_MODEL_ID` carry the adapter's `045e:02fe` (`ID_MODEL=XBOX_ACC`), on the event node and on the input device.
- **Suspend on hardware** (the M1 retry, `config-checklist`, deep sleep): the side panel's remaps worked again after resume, with no key stuck. But the service did a full release on the way: the kernel spent **11.4 s between suspend entry and exit**, with every process frozen and the monotonic clock running, so on thaw the service's 1 s grace for an inactive session and its 2 s engine timeout had both expired before the engine thread had run ("the engine didn't answer within 2 s", virtual devices destroyed and re-created). Fixed in M2 step 1: those waits count only time the service was running, and the watchdog check skips a tick that woke late; the `freeze` scenario plays this with `SIGSTOP` and `SIGCONT` in the VMs.
  - **With that fix, a second run still released everything:** NVIDIA's sleep scripts switch to their own virtual terminal, so the session is really inactive while the service runs. `nvidia-suspend.service` switched about 1.5 s before the freeze (KWin then lost the display, "EACCES"); after the thaw, `PrepareForSleep(false)` and `nvidia-resume.service`'s switch back came about 1.3 s later. Both exceed the 1 s grace.
  - **With the second fix** (no release for an inactive session while a suspend is under way or in the second after it), a third run kept everything: no release and no virtual device destroyed; in a fourth, the side panel's remaps worked before suspend and after resume.
- **The Xbox Wireless Adapter after suspend:** on resume, xone removes the adapter's GIP bus, so the pad disappears (its node removed). The pad comes back as a new input device (a new `inputN`) once it reconnects, about 50 s later in this run.

### G-keys on hardware (ROADMAP M2 step 3, 2026-12-01)
Checked by the author with the release build run in a terminal and `crates/sim/fixtures/config-g-keys/` (G2 → A, M1 → B, MR → next profile), all as expected:
- The keyboard is put in hardware mode when the service starts, then unlocked for the preset (about 20 ms after its virtual keyboard was created); G2 and M1 send their mappings and G1, unmapped, types F1 through the virtual keyboard.
- MR switches profile; the G-keys are locked again (G1 types F1 from the keyboard) and unlocked when the profile comes back.
- The emergency stop locks them; resuming unlocks them.
- After suspend and resume the G-keys stay remapped (the mode is sent again on resume).
- After the service is killed, the G-keys stay unlocked and send nothing; `--restore-devices` puts them back in hardware mode.

### Naga panel in use on hardware (ROADMAP M2 step 4a, 2026-12-01)
Checked by the author with the release build run in a terminal and `crates/sim/fixtures/config-panels/` (side 1 → A on the 12-button panel, B on the 7-button panel), all as expected:
- Swapping to the 7-button, 2-button and 12-button panels selects each one a moment later (the swap report held for 1 s); side 1 follows the panel in use.
- The panel in use is saved per slot and used at the next start.
- With a wrong saved panel (the 12-button panel attached while the service was stopped, the 7-button panel saved), a press of side 8 selects the 12-button panel; that press itself goes through unchanged.

### Naga DPI on hardware (ROADMAP M2 step 4b, 2026-12-01)
Checked by the author with the release build run in a terminal and `crates/sim/fixtures/config-dpi/` (stages 800, 1800, 3200, starting on stage 2; side 5 next stage, side 6 holds stage 1), all as expected:
- The preset starts on stage 2; side 5 steps through the stages with their notifications; side 6 holds stage 1 while held.
- Pause, the emergency stop and suspend give the mouse its own DPI (8000) back; resuming and waking put the stage back.
- Replugged, the mouse comes back on stage 2.
- Killed, the service leaves the stage DPI; `--restore-devices` writes the own DPI back.
- Afterwards the mouse's current and stored DPI were both 8000 (`naga_dpi.py read`): nothing was written to its onboard storage.

### Virtual pad on hardware (ROADMAP M2 step 5a, 2026-12-01)
Checked by the author with the release build run in a terminal, `crates/sim/fixtures/config-pad/` (LT → A, X → key A, RB with turbo) and KDE's Game Controller settings page:
- *Identify* rumbles the pad twice.
- The virtual "Microsoft X-Box 360 pad" works: A, the sticks, the d-pad; LT past half its travel presses A and its axis stays still; RT moves its axis smoothly; X types A (`q` on AZERTY) through the companion keyboard while the viewer shows nothing for X.
- The real "Microsoft Xbox Controller" is listed next to it and stays still (the ghost, until the helper, step 6).
- Paused, the virtual pad goes and the real pad works again.
- RB with turbo can't be judged in the settings viewer, which redraws too rarely for 50 ms presses (pressed, released or flickering at random); in the test VMs the virtual pad's RB goes down every 100.0 ms and stays down 50 ms (`pad` scenario, kernel timestamps).

### Virtual pads by slot and Controller 1 on hardware (ROADMAP M2 step 5b, 2026-12-02)
Checked by the author with the release build run in a terminal and KDE's Game Controller settings page, all as expected:
- `config-pad`: the pad switched off keeps its "Microsoft X-Box 360 pad"; switched on again, it drives the same one (still a single virtual pad). On *Desktop* (no entry) the virtual pad stays as pure pass-through (LT moves its own axis); the pad switched off there, the virtual pad goes.
- `config-c1` (the G910's A key → A on Controller 1, the pad has no preset): with the pad off, a virtual pad appears at start and the key presses its A; the pad switched on takes it over (still a single virtual pad), and both the pad's buttons and the key work on it.
- Two identical pads (co-op) are supported in theory and covered by the `coop` scenario, untested on hardware (one pad on hand).
- A pad without a usable serial that comes back on another port takes over the only kept virtual pad of its type whose last pad had none (`SPEC.md` §4.2 rule 3): covered by the `pad-moved` scenario with simulated pads, untested with a real pad (the reference pad has a serial).

### The controller helper on the reference machine (ROADMAP M2 step 7, 2026-12-02)
The author's checklist, with the helper's release build installed by the author and the service run from a terminal, the xone pad through the adapter, preset `config-pad` (`crates/sim/fixtures/`).
- **Hidden while remapped:** the pad's event and `js` nodes `0 root:root`; Identify rumbles it through the service's open file.
- **Ember Knights (Proton):** works with **Steam Input off and on**; one player, the remaps (LT as A, RB repeating) apply in both; Steam lists one controller. Steam Input's own remapping on top of ours wasn't tried.
- **Rumble forwarding:** another game rumbled the pad while it was remapped (through the virtual pad). Ember Knights didn't rumble during the check; what makes it rumble is unknown.
- **Pad turned off and on** during the game: the same player again, remapped, hidden from the start.
- **A switch to a text console** (about 10 s) and back, and **suspend and resume**: remapped and hidden again.
- **Service killed:** the nodes back to `660 root:input` at once; hidden again when it restarts. **Helper killed** (twice): its cleanup shows the pad, the socket starts a new helper and the service hides it again, all within about 0.2 s (journal timestamps). **Clean stop:** `660 root:input`.
- The controller's companion device (the service's virtual keyboard and mouse for it) carries the pad's ids; it's virtual and not a joystick, so it's never hidden.

### Player order in SDL games (ROADMAP M2 step 7, 2026-12-02)
`run/pad-order.py` lists the controllers in SDL's index order (what games number players by) through the VM's own SDL3 (3.4, with `sdl2-compat`), in the Nobara KDE and Bazzite KDE test VMs with simulated pads and the controller helper installed (scenario `player-order`).
- **A game already running** adds pads in the order they appear: the virtual pads in creation order.
- **A game started afterwards** lists them in creation order too, **not by event number** (the second virtual pad on `event6`, the first on `event10`: still first, second) **and not by sysfs path as text** (the first on `input7`, the second on `input10`: still first, second). `inputN` numbers only grow, so this is creation order.
- **No ghost pad:** a pad hidden from the start never shows up in a running game's list; a pad hidden later shows up until its hide, then only its virtual pad.
- Inferred, not checked: since the order isn't by path, a Native pad of another type lands by when its device was created, physical or not; physical pads can't be simulated. Proton's own enumeration (`winebus`) isn't covered: only with a game.

### Root helper spike (ROADMAP M2 step 6, 2026-12-02)
`helper_hide.sh` (the hide and restore rules by hand) and `fd_pass.py` (root hands the hidden node to the user), as root in the Nobara KDE and Bazzite KDE test VMs, with the author's pad passed through from the reference machine (libvirt USB passthrough).
- **xone doesn't work through USB passthrough.** With the Xbox Wireless Adapter, `xone_dongle` loaded its firmware but the pad never connected (pairing included); with the pad on a USB cable, `xone_wired` made its GIP bus but the pad never registered on it. After the VM released it, the adapter didn't enumerate on the host (`Invalid ep0 maxpacket`) until it was unplugged and plugged in again. The VM also binds the adapter to `mt76x2u` (Wi-Fi) first; the reference machine has a local rule that gives it to `xone_dongle`. So the spike used the wired pad with **`xpad`**, which works through passthrough; the hide rules don't depend on the driver.
- **The pad over a USB cable with `xpad`:** "Microsoft X-Box One S pad", bus **USB (`0x0003`)**, `045e:02ea`, version `0x0511`, `phys` `usb-…-4/input0`; the same buttons (A `BTN_SOUTH`, B `BTN_EAST`, X `BTN_NORTH`, Y `BTN_WEST`…), axes (sticks, triggers, hat) and force feedback as over xone. Over xone (adapter or cable) its bus is `0x0006`, so its definition lists both.
- **Hide** (rules in `/run/udev/rules.d/`, `72-` and `99-zz-`, matching `ATTRS{id/vendor}` / `ATTRS{id/product}` and not `/devices/virtual/`): the joystick event and `js` nodes become mode 0, `root:root`, with no ACL and no `uaccess` tag; the user can't open them (`EACCES`). Both rule files pass `udevadm verify`.
- **Handing the node out:** root opens the hidden node and passes the open file over a Unix socket (`SCM_RIGHTS`), then closes its own copy; the user grabs it and reads every press.
- **Programs that already had it open:** the announce (a synthetic remove, then add, `udevadm trigger`) shows them the pad removed and added again, which is what SDL and Steam act on; reopening it then fails. A program that ignores udev keeps its file without errors and, with the service's grab, reads nothing. The input device's `inputN` doesn't change with a hide.
- **Session switch:** after a switch to a text console and back, the hidden nodes stay without ACL (logind doesn't grant it back without the `uaccess` tag). Nobara and Bazzite alike.
- **Reconnect while hidden** (the USB device re-authorized): the pad comes back as a new input device (a new `inputN`), hidden from the start.
- **Restore** must announce (remove, then add): with a change event only, the nodes came back mode `060`, `root:root`. With the announce: `root:input`, 660 (664 for `js` on Nobara), the ACL and the `uaccess` tag back.
- **The app's own virtual pads:** under a rule for `045e:028e`, a uinput pad with that id stays visible (`root:input` 660): the `/devices/virtual/` exclusion works.
- **InputPlumber** is active in the Nobara VM, as on a fresh Nobara install (installed but disabled on the reference machine), and inactive in the Bazzite VM; in both it left the `xpad` pad alone. No SELinux denial from the rules on Bazzite.

### Simulated HID devices in the test VMs (ROADMAP M2 step 2, 2026-12-01)
Checked with the `vendor-sim` scenario on Nobara KDE and Bazzite KDE.
- **Bazzite ships OpenRazer** (`openrazer` and `kmod-openrazer` packages): its `razermouse` module claims `hid:b0003g*v00001532p00000067`, i.e. a Naga Trinity on the USB bus, so on Bazzite a real Naga is driven by OpenRazer's driver rather than `hid-generic`. `hid-logitech-hidpp` doesn't claim the G910 (`046d:c335`).
- **uhid devices on the virtual bus (`0x06`) get `hid-generic` only**, whatever their vendor and product ids, so the simulator uses that bus; a USB bus with the Naga's ids would let OpenRazer's driver bind to a device that has no USB device behind it.
- **The kernel makes evdev nodes only from application collections it maps** (Generic Desktop, consumer…): a uhid device whose descriptor holds only vendor-page collections gets a hidraw node and no evdev node. The Naga's real interface 1 collections on Generic Desktop usage 0 are what give its `ABS_MISC`-only node.
- **A set-feature request uhid never answers fails with `EIO` after about 5.2 s**; on the real Naga the same stall gave `ETIMEDOUT` after 5 s.
- **Access to a simulated hidraw node:** a udev rule matching the parent HID device's `HID_PHYS` through `IMPORT{parent}` gave no ACL; matching `DEVPATH=="/devices/virtual/misc/uhid/*"` works.

## Not verified yet
Each item names the roadmap item that will check it.
- **Root helper with xone pads** (the spike used `xpad`, xone fails through USB passthrough), and the helper's crash cases (service killed, helper killed, both): with the helper itself, on the reference machine (ROADMAP M2 steps 6 and 7).
- **Ghost controller** in a game that gives player 1 to the first pad it finds, to confirm the helper fixes it. Needs such a game (ROADMAP M2).
- Low priority: **Steam Input's own remapping layered on ours** (a Steam Input layout applied to our virtual pad). Expected to work like on any Xbox 360 pad; a README note for friends in M5.
- **The pad's `uniq` over a cable and over the adapter:** whether it's the same value (ROADMAP M2).
- Optional: Ember Knights' usable turbo rate on X (attack) (ROADMAP M2).
- **Player order under Proton** (`winebus`): checked for native SDL3 games (Player order in SDL games, above), not for a Proton game, and not with a physical Native pad of another type (ROADMAP M2 step 7, ADR 0009).
- **The hide rules with InputPlumber managing the pad** (it was inactive in Bazzite and left the `xpad` pad alone in Nobara) (ROADMAP M5, Bazzite test matrix).
- **A Naga Trinity on Bazzite with OpenRazer's driver:** its evdev and hidraw nodes, whether DPI requests from the app work alongside `openrazer-daemon`, and whether the daemon changes the DPI by itself (ROADMAP M5).
- **ACLs after the access rule is installed or removed:** whether `/dev/uinput` and the input nodes get or lose their ACL without a replug (ROADMAP M5).
- **InputPlumber running** while the service starts: the warning and the `status` line (ROADMAP M2 step 5b; InputPlumber isn't active in the Bazzite test VM, so only its absence is tested).
- **Absolute positions on a real multi-screen layout at a scale other than 100 %** (the reference machine's two screens are at 100 %; the VMs checked one screen at 150 %).
- **Naga side panel:** querying the attached panel at startup, and the 2-button panel's buttons. Both need the Razer protocol (ROADMAP, After v1).
- **8BitDo Ultimate 2**, once on hand: evdev nodes and codes in each connection mode (2.4 GHz dongle XInput, D-Input, Bluetooth, wired), whether the back paddles emit separate events in each, and which VID:PID it reports in each mode (reportedly `045e:028e` in XInput, the same as our virtual pad) (ROADMAP, After v1).
- **The Xbox 360 identity's stick and trigger ranges and version** (`data/virtual-pads/xbox360.toml`) on a real pad that reports it, e.g. the 8BitDo in XInput mode; read from the xpad source until then (ROADMAP, After v1).
- **Steam Controller (newer model)**, once on hand: kernel driver and evdev nodes, hidraw use by Steam, back buttons, trackpad and gyro events, behaviour without the Steam client (ROADMAP, After v1).
