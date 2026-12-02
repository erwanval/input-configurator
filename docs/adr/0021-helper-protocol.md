# ADR 0021: The service talks to the root helper in short text commands over a socket-activated Unix socket, open files passed alongside

- **Status:** Accepted (2026-12-02). To check while building it (ROADMAP M2 step 6): the session files' format on Nobara and Bazzite, and that restoring on connection loss and at helper start covers the crash cases.
- **Related:** `SPEC.md` §5.2 (Controllers, Ghost controller), §6.3 (Controller helper, Updates); `ROADMAP.md` M2, M5; ADRs 0001 (the helper), 0010 (static musl), 0013 (T2: the helper depends only on `helper-proto` and `rustix`), 0014 (T3: the GUI ↔ service IPC), 0020 (T9: the helper protocol version); `spikes/README.md` (Root helper spike).

## Context

The helper is root code that must stay small enough to review in full (ADR 0001). Its whole dependency tree is `helper-proto` and `rustix` (ADR 0013, checked by `cargo xtask check-deps`), and it is a static musl binary (ADR 0010): no serde, no JSON, no D-Bus library, no libsystemd.

What it must do (`SPEC.md` §6.3, ADR 0001 and its amendments):
- hide a pad **type** (its VID:PID) while that type has virtual pads, so pads of that type that connect later are hidden from the start; hand the service the open joystick event node of each pad of that type; restore on request;
- accept requests only from the active local session's user, except a restore from the user who asked for the hide;
- restore everything a connection hid when it drops, everything at start (leftovers of a crash), and every hide owned by a session that becomes inactive;
- name devices by sysfs path only, check them itself, and write rules only from values it read from sysfs;
- say its protocol version first, so the service can tell an old or foreign helper from the right one.

The spike (`spikes/README.md`, 2026-12-02) settled the mechanism: rules `72-input-configurator-hide.rules` and `99-zz-input-configurator-hide.rules` in `/run/udev/rules.d/`, matched on the input device's own ids and not `/devices/virtual/`; an announce (a synthetic remove, then add) on hide and **always on restore** (a change event alone left the nodes mode `060`, `root:root`); the node handed over `SCM_RIGHTS`, the helper's own copy closed at once.

## Decision

### Transport
- A **systemd socket unit** (system), `input-configurator-helper.socket`: `ListenStream=/run/input-configurator-helper.sock`, `SocketMode=0666`, `Accept=no`. Anyone may connect; the helper decides who may do what (below). The service unit `input-configurator-helper.service` is started by the socket and gets it through `LISTEN_FDS` (read from the environment; no libsystemd).
- One helper process serves every connection with `poll`. It exits when no client is connected and nothing is hidden, after 30 s.

### Hello
- On connect the helper sends one line first, at most 128 bytes: `ICFG-HELPER <protocol> <build>\n`. `<protocol>` is the helper protocol version (an integer, ADR 0020); `<build>` a hash of the helper's own source, for diagnostics and updates. This shape never changes.
- The service checks the protocol version on every connect; on a mismatch it closes the connection and the helper counts as missing (the controller view offers to repair it, `SPEC.md` §6.3).

### Messages
- After the hello, each message is a **frame**: a 4-byte little-endian length, then that many bytes of UTF-8 text, at most 4 KiB. A message is a command word and space-separated arguments; sysfs paths are checked to hold no space, newline or `..` before anything else.
- **Requests** (service → helper), each answered in order:

  | Request | What the helper does |
  |---|---|
  | `hide <sysfs path>` | Checks the path (below) and hides the **type** of that pad: reads its bus, vendor and product from sysfs, adds the type to the two rule files (written whole each time, from the numbers it read), reloads udev, and announces each matching physical joystick node and hidraw node of the same HID device. Answers `ok <vid> <pid>`: the type as the helper read it. |
  | `open <sysfs path>` | Checks the path and that its type is one this connection hid. Opens its joystick event node, checks with `fstat` that it is that device, and answers `ok` with the open file attached (`SCM_RIGHTS`); then closes its own copy. Used for each pad of a hidden type: at the hide, and when one connects later (hidden from the start). |
  | `restore <vid> <pid>` | Removes that type from the rules, reloads udev and announces its nodes (remove, then add), so programs see the pad come back. Accepted only for a type this connection hid, as the helper answered it to `hide`: the ids aren't written anywhere, only compared, and a sleeping pad has no sysfs path to name. |
  | `restore-all` | The same for every type this connection hid. |

- **Checking a path:** under `/sys/devices/`, not under `/devices/virtual/`, an input device (`inputN`) with an event node that udev marks `ID_INPUT_JOYSTICK=1` (read from `/run/udev/data/c13:<minor>`), its ids read from its own `id/` files.

- **Answers** (helper → service): `ok`, or `error <message for the log>`. There are no unprompted messages; the service learns of new pads from udev, as for any device, and asks `open`.
- `restore` is the one request that doesn't name a sysfs path: it names the type the helper itself reported, for the reason above (`SPEC.md` §6.3).
- The message types live in `helper-proto` (no dependencies): encoding, decoding, the checks on paths and ids, and the hello. Both binaries use them; the service also runs on the same version as the helper it installed (`SPEC.md` §6.3, Updates).

### Who may do what
- On each connection the helper reads `SO_PEERCRED`. **`hide` and `open`** are accepted only from a uid that has an **active local session**: logind's session file in `/run/systemd/sessions/` with `ACTIVE=1`, `REMOTE=0` and a seat. **`restore` and `restore-all`** are accepted from the uid that made the hides, active or not (`SPEC.md` §6.3).
- **Hides belong to a connection.** Its hides are restored when it closes (the service exits, crashes or is killed), and when the session of its uid becomes inactive: the helper watches `/run/systemd/sessions/` with inotify (logind replaces each session file on a change) and re-reads the files. Two connections hiding one type share its rule; the type is restored when the last of them restores it.
- **At start** the helper removes any `*input-configurator-hide*` rule left in `/run/udev/rules.d/`, reloads udev and announces joystick nodes, so a crash never leaves a pad hidden.

### Test builds
- With the Cargo feature `simulated-devices` (ADR 0012, never in a release, `--version` lists it), the helper also accepts simulated pads: `phys` starting `ic-sim/`, under `/devices/virtual/`, and its rules then match that `phys` instead of excluding virtual devices.

## Rejected options

| Option | Why not |
|---|---|
| **D-Bus** (system bus, a polkit-checked method) | Needs a D-Bus library in the root binary (or a hand-written protocol implementation), against ADR 0013's dependency rule; polkit adds a second policy to review. The socket's peer credentials and logind's session files give the same check with `rustix` alone. |
| **The same frames as ADR 0014 (JSON)** | JSON needs serde in the helper. The helper's messages are four commands with a few arguments; text is enough and can be read in a trace. |
| **A binary encoding** (fixed structs) | No smaller in code than four text commands, harder to read in a trace, and versioning is the same. |
| **One helper process per connection** (`Accept=yes`) | Two services (two users switching) would each get a process that doesn't know the other's hides, while both edit the same rule files. One process keeps the rules consistent. |
| **Watching logind over D-Bus** for session changes | The D-Bus library again. The session files are what systemd's own `sd-login` reads; inotify on their directory needs only `rustix`. |
| **Polling the session files** every second | Wakes a root process forever while pads are hidden; inotify wakes it only on a change. |
| **The helper telling the service about new pads** (events) | The service already sees them through udev (removed and added again by a hide, or newly connected); a second channel for the same news would be redundant. |

## Consequences

- The helper's code is the frame reader, four commands, the rule writer, `fstat` and inotify: small enough to review in full (ADR 0001).
- `helper-proto` holds the only parsing of request strings, with unit tests on hostile input (paths with `..`, spaces, newlines; ids that aren't 4 hex digits; oversized frames).
- The session files are logind's internal format, read by `sd-login` for decades; a change there would show at once in the layer 5 tests on the four test VMs (ADR 0012). Checked on the reference machine (Nobara, 2026-12-02): the keys are there, and systemd's own `manager` session for the user (`CLASS=manager`, `ACTIVE=1`, `REMOTE=0`) has no `SEAT`, so the seat condition is what keeps it out. [OPEN] Check the same keys on Bazzite while building it.
- The service treats a missing, refused or mismatched helper the same way: no hiding, the ghost pad visible, the controller view's offer (`SPEC.md` §5.2 Ghost controller).

## Amendments

### 2026-12-02, from building it (ROADMAP M2 step 6)
Checked in the Nobara KDE and Bazzite KDE test VMs with simulated pads (scenarios `helper` and `helper-requests`).
- **[OPEN] resolved: the session files on Bazzite** have the same keys as on Nobara; hides from the test user's session are accepted on both.
- **The helper's own restore on an inactive session waits 5 s** (monotonic time) and is skipped if the session is active again by then. Around suspend the session is inactive for a moment (2.8 s with NVIDIA's sleep scripts on the reference machine, `spikes/README.md`), and suspend keeps pads hidden (`SPEC.md` §5.2 Profiles and state). The service itself still restores after 1 s of a real switch; the helper's restore covers a service that doesn't. Checked: a 2.5 s switch to a text console keeps a hide, a 7 s one restores it.
- **Restoring when the helper stops or crashes:** its unit runs `<helper> cleanup` as `ExecStopPost=`, which does what the helper does at start: it removes the rule files and announces the nodes of the types listed in them, and no others, so nodes another tool hid (InputPlumber) are never touched.
- **Rule details:** a type is a VID:PID on any bus (the Xbox One pad has one VID:PID over xone, bus `0x0006`, and over `xpad`, bus `0x0003`). The input rule also requires `ENV{ID_INPUT_JOYSTICK}=="1"`, so only joystick nodes of the type are hidden; the hidraw rule matches the HID device's own name, `KERNELS=="*:<VID>:<PID>.*"` (uppercase, as the kernel writes it). After announcing hidden nodes, the helper removes their ACL itself (`system.posix_acl_access`); mode `0000` already makes it ineffective.
- **Limits:** 32 connections at once (more are closed at once) and 64 KiB of unanswered input per connection; a frame over 4 KiB closes the connection.
- **The service's side:** the session reports the device types that have virtual pads and the pads driving one; the service hides the type of each such pad and restores a type when it has no virtual pad left. A pad of a hidden type that connects is opened through `open` and grabbed at once (no program saw its state), and every use of its node (axis ranges, Identify) goes through that open file. The announce's remove and add events arrive within the service's 250 ms hotplug burst and the device keeps its `inputN`, so the service never sees them as a disconnect and keeps its open file. When the connection closes, the service reconnects (the socket starts a new helper) and hides again; while the helper is missing and a pad needs it, it tries every 2 s, and `status` says why it's missing.
