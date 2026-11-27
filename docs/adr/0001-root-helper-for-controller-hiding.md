# ADR 0001: Small root helper to hide remapped controllers

- **Status:** Accepted (2026-11-22). The hiding mechanism is confirmed by a spike at the start of roadmap M2.
- **Related:** `SPEC.md` §4.3, §5.2 (Controllers, Ghost controller), §6.3; `docs/research/engine-comparison.md` §2.

## Context

When the service remaps a controller, it grabs the real pad and sends its input through a virtual "Xbox 360 pad". Games then see **both** pads: the virtual one, and the real one, which stays silent because it is grabbed. That silent pad is the "ghost". It was verified with Ember Knights under Proton: Steam and Proton open both pads.

The ghost is harmless in games where players join by pressing a button. It breaks games that give player 1 to the first pad they find, because that may be the silent one.

Hiding the real pad from games needs **root**. Device permissions are per user, not per program. The service and the games run as the same user, so there is no permission setting that lets our service open the pad while games can't.

Alternatives considered:

| Option | Why it was rejected |
|---|---|
| **Global `SDL_GAMECONTROLLER_IGNORE_DEVICES`** in the user environment (`~/.config/environment.d/`) | It is read when each program starts and never changes. During pause, after the emergency stop, while the pad is Native, or with the service stopped, there's no virtual pad but the real pad is still hidden, so **SDL games have no controller at all**. It also only works for SDL games (Godot games ignore it), and Steam Input may overwrite it. |
| **Per-game launch option** with the same variable | The same dead end, for that game. It is worse in one way: the option stays forever, so the game has no controller whenever the pad isn't virtualised (e.g. next week, with the pad Native). |
| **Launch wrapper** that sets the variable only if the pad is virtualised at launch | It fixes the "next week" case. But pausing or the emergency stop *during* a game still leaves that game without a controller until it restarts, and every affected game needs a one-time setup. |
| **No hiding** (only detect the ghost and explain) | No dead end, but games that give player 1 to the first pad stay broken. |
| **Delegate controllers to InputPlumber** | A whole root daemon we don't control. Its profiles can't do turbo, toggle or macros, so we would still need our own engine on top of it. |

## Decision

v1 includes a **small root helper**: a separate binary run by a systemd **system** unit, socket-activated. Everything else stays in the user service; the helper does only the following.

### Exact scope: what the helper does
1. **Hide** the nodes of a remapped controller (its evdev event node, its `js` node, and its hidraw node if it has one). It uses InputPlumber's approach:
   - udev rules in `/run/udev/rules.d/` that set mode `0000` and remove the `uaccess` tag;
   - removing the existing ACL;
   - re-creating the node, so programs that already had it open (e.g. the Steam client) drop it.

   The rules live in `/run`, so they disappear at reboot.
2. **Open** those nodes as root and **hand the open file to the user service** over its socket. This is needed because once a node is hidden, the user service can't open it either, for example when the pad reconnects after sleep.
3. **Restore** (un-hide) the nodes:
   - when the service asks (pause, emergency stop, pad back to Native, profile switch that no longer needs the pad);
   - **automatically when the service's connection drops**: crash, exit, or the emergency stop's forced exit;
   - when the helper stops;
   - **when the helper starts**: it removes leftover rules from a previous crash.

### What the helper never does
- Read, parse or log input events.
- Write to any device or its firmware.
- Touch keyboards or mice: it only accepts nodes that udev marks as joysticks (`ID_INPUT_JOYSTICK`), and never our own virtual devices.
- Persist anything outside `/run`.
- Talk to the network, or accept requests from anyone except the user of the active local session (checked with the socket's peer credentials).

### Installation and updates
- Installed with the same single `pkexec` prompt as the udev rule.
- The binary is root-owned and lives outside `$HOME` (`/usr/local/libexec/input-configurator/`), so no user program can replace it. The units go in `/etc/systemd/system/`.
- An update asks for `pkexec` again only when the helper itself changes. Uninstalling removes it.
- The setup dialog and the README state why root is needed and list the scope above, in plain words.

## Consequences

- **No ghost pad, in any game or launcher, with no per-game setup.** This also covers games that ignore SDL hints.
- **Pause and the emergency stop really do give the controller back**, even during a game: the real pad is un-hidden and appears as a newly connected controller (most games handle that).
- **The "no root process" principle becomes "one small root helper with a strict, documented scope".** It is a privileged component, kept small enough to review in full.
- **Restoring is safety-critical.** Restore on connection loss and on helper start are mandatory, and the emergency stop must work even when the helper doesn't answer. In the worst case (both processes dead), the rules in `/run` disappear at reboot, and a replug recreates the node.
- **To verify in the M2 spike:**
  - hiding and restoring on the xone pad;
  - that logind doesn't re-grant access on a session change;
  - all the crash cases (service killed, helper killed, both);
  - that `/usr/local` and `/etc/systemd/system` are writable and persistent on Bazzite.
- **If the user declines the helper at install:** controllers are still remapped, the ghost pad stays visible, and the controller view explains it and offers to install the helper. Keyboards and mice are unaffected.

## Amendments

### 2026-11-22
- **Hidraw nodes:** the helper accepts a controller's joystick event and `js` nodes (`ID_INPUT_JOYSTICK`), plus the hidraw nodes of the **same HID device**. Hidraw nodes never carry `ID_INPUT_JOYSTICK`, so the joystick-only check alone would refuse them, and they are the nodes games read around a grab (Bluetooth pads, Sony pads, Steam Controller). Keyboards and mice stay out of scope.
- **When it is installed:** not at first run. The GUI offers the helper (one `pkexec` prompt) the first time a controller is given a preset, so a user who only remaps a keyboard or mouse never sees a root prompt for it. Declining keeps the offer in the controller view. If the udev rule is needed at the same moment, one prompt covers both (`SPEC.md` §6.3).

### 2026-11-24
- **A profile switch no longer un-hides a pad.** A virtual pad now survives profile switches as pure pass-through, so its real pad stays hidden. The pad is restored on a full release (pause, emergency stop, clean exit, inactive session), and when its virtual pad is destroyed because the pad disconnected while the active profile doesn't need it. "Pad back to Native" and "profile switch that no longer needs the pad" in point 3 above now only happen through those (`SPEC.md` §5.2 Controllers, Ghost controller).

### 2026-11-26
- **When it is installed** (replaces the 2026-11-22 entry): **at first run**, in one `pkexec` prompt together with the udev rule when that is needed. The download contains the helper anyway, and installing it up front avoids a root prompt in the middle of a session. Accepted cost: a root prompt at every first run, including on distros where device access already works and keyboard-only machines, and every update that changes the helper asks for root. Declining skips only the helper; the controller view keeps offering it (`SPEC.md` §6.3, §5.2 Ghost controller).
- **New pads of a virtualised type are hidden from the start.** While a type has virtual pads, the helper keeps a rule scoped to that type's VID:PIDs (joystick nodes and the hidraw nodes of the same HID device only), so a newly connected pad of that type is created hidden and opened through the helper, as after sleep. Games no longer see it for a moment before its virtual pad appears. The rule goes when the type's last virtual pad does (`SPEC.md` §5.2 Ghost controller).

### 2026-11-27
- **The type-wide hide rule** (2026-11-26) matches physical devices only, never devices under `/devices/virtual/`: the app's own virtual pads use the Xbox 360 id `045e:028e`, which real pads share (`SPEC.md` §5.2 Ghost controller).
- **Restores across a session change:** the helper accepts a restore request from the user who asked for the hide, even once that user's session is no longer active, and it watches logind itself and restores every hide owned by a session that becomes inactive (`SPEC.md` §6.3). Every other request still needs the active session's user.
- **Helper restart:** when the helper restarts while the service runs (it un-hides everything when it starts), the service reconnects and asks again to hide every pad that has a virtual pad. An update restarts the helper before the service (`SPEC.md` §5.2 Ghost controller).
- **The service's own hide events:** hiding re-creates the node, so the service sees it removed and added again. Those events aren't a disconnect; the service grabs the new node again. Whether the node's `inputN` changes is checked in the M2 spike.
- **Handing out nodes:** the helper hands the service only the pad's joystick event node and closes its own copy at once, since a grab lasts as long as any process holds the open file; the `js` and hidraw nodes are hidden but never handed out in v1. Requests name a device by sysfs path only; the helper checks it and writes rules only from values it read itself, never from request strings (a rule's `RUN+=` runs as root).
- **Rule matching and files:** rules match the input device's own ids, never the USB-level ids (behind the xone adapter, the adapter's). They go in `72-input-configurator-hide.rules`, after every rule that adds `uaccess` and before `73-seat-late.rules`, plus a `99-zz-` file that removes `uaccess` again after later rules (`SPEC.md` §5.2 Ghost controller, `ROADMAP.md` M2).
- **Lifetime:** the helper never exits on its own while a client is connected or a node is hidden.
- **Version:** the helper has its own protocol version, checked by the service on connect, so an update replaces it only when its code changed (`SPEC.md` §6.3).
- **Install mode** (added to the scope): run only through `pkexec`, it performs an update's root step, checking the new files' minisign signature itself and refusing older versions, so a user-level process can't swap the files between the GUI's check and the install.
- **Bazzite persistence** of `/usr/local` and `/etc/systemd/system` is checked on the T0 Bazzite VM and, across an OS update, in M5 (not in the M2 spike).
