# ADR 0014: T3 — GUI and service talk over a Unix socket, with length-prefixed JSON frames after a fixed text hello

- **Status:** Accepted (2026-11-28).
- **Related:** `SPEC.md` §5.1 Feedback and testing, §5.2 Keys and keyboard layout, Undo and redo, §6.2, §6.3 (Updates), §6.5 (Ownership), §7.2, §7.12; `ROADMAP.md` T3, M0, M4; ADRs 0003 (tray in the service), 0004 (safety), 0013 (T2), 0016 (T5); spike T0 (`spikes/t0/README.md`).

## Context

What the channel must carry (`SPEC.md`):
- **Requests and responses:** every configuration change (the service owns the files, §6.5), undo and redo (the history lives in the service, §5.2), pause and resume, export and import, backups, diagnostics.
- **Events the service pushes:** state changes (active profile, pause, device status, file errors), a configuration change made elsewhere (hand edit, tray, a button), the request to raise the GUI's window.
- **Live streams with keystrokes**, only while a GUI is connected and never logged (§5.1 Feedback and testing): live feedback, the Test view, press to find, key capture, the GUI recorder. Press to find uses the service's stream of physical keys, even for grabbed devices (§7.2).
- **Clients:** the GUI, and a small command-line client (`input-configurator-service pause | resume | status`, ROADMAP M0). The tray is inside the service (ADR 0003), so it needs no IPC.
- **A fixed hello** first, with a magic value, the IPC version and the app version, whose shape never changes, so a GUI and a service of different versions can always detect it and offer *Finish update* (§6.3).
- **One GUI at a time** (§7.12): launching it again brings the open window to the front.

Spike T0 used one text line per message over a Unix socket. A client `read()` saw half a line because the service wrote it in several calls; reading by line fixed it. The lesson is that messages need explicit framing.

## Decision

### Transport
- **A Unix stream socket** at `$XDG_RUNTIME_DIR/input-configurator/service.sock`. The folder is mode `0700` and the socket `0600`. The service creates it and tells systemd it is ready once it listens (`Type=notify`, `SPEC.md` §5.2).
- **Peer check:** on every connection the service reads `SO_PEERCRED` and closes it unless the uid is its own.

### The hello (fixed forever)
- Each side sends one ASCII line first, at most 128 bytes, in one write:
  `ICFG-HELLO <ipc-version> <app-version> <role>\n`
  - the service's `<role>` is `service`; a client's is `gui` or `cli`;
  - `<ipc-version>` is an integer, `<app-version>` the release version (`0.4.0`).
- The client reads the service's line, then sends its own. If the IPC versions or the app versions differ, both sides stop after the hello: the GUI shows *Finish update* (§6.3), the CLI prints both versions and exits with an error. Nothing after the hello is parsed across versions.
- This shape (the magic, three space-separated fields, one line) never changes. Everything after it may change with the IPC version.

### Frames
- After the hello, every message is a **frame**: a 4-byte little-endian length, then that many bytes of **JSON** (UTF-8, `serde_json`). A frame is at most 16 MiB; a larger length closes the connection. Each frame is written in one buffered write and read whole before it is parsed.
- Three message kinds share the connection:
  - `request` `{ id, body }` from the client;
  - `response` `{ id, result }` from the service, `result` being `ok` with a value or `error` with a code and a message for the user;
  - `event` `{ body }` from the service, unprompted.
- Message bodies are Rust enums in the `ipc` crate (ADR 0013), shared by both sides, which always run the same version (the hello guarantees it). There is no need for a schema that tolerates unknown fields.

### Who may do what
- **One `gui` connection at a time.** A second `gui` hello gets a `busy` event and is closed, and the connected GUI gets a `raise-window` event. The GUI's own single-instance check (below) normally catches the second launch first; this check also covers a GUI that skips it.
- **`cli` connections** may send only status, pause and resume requests (ROADMAP M0). They never receive a keystroke stream or change the configuration.
- **Keystroke streams** (live feedback, Test view, press-to-find keys, key capture, recording) exist only for the `gui` connection, only while it has subscribed, and stop when it disconnects. They are never written to a log (ADR 0019).
- **A GUI disconnect** ends what depends on it (§5.1 Macros, §5.2 Keys): key capture's grab ends at once, a GUI recording is discarded, and the streams stop.

### Back-pressure: the engine never waits for IPC
- The engine hands stream events to the IPC side through a bounded queue (1,024 events) and never blocks on it. When the queue is full, stream events are dropped and the GUI gets one `stream-overflow` event, so the Test view can show a gap. Responses and state events are never dropped.
- A client that stops reading is disconnected once its unsent data passes 4 MiB.

### GUI single instance
- The GUI binds its own socket, `$XDG_RUNTIME_DIR/input-configurator/gui.sock`, at start. If another GUI already holds it, the new one sends `raise` and exits. This works even when the service isn't running, which is when the GUI's banner matters most (§7.12).

### Accepted risk
The live key stream gives the keys of **grabbed** devices too, which no other program can read: grabbed nodes deliver nothing to other openers, and the user can't read the app's virtual keyboards (`spikes/README.md`). Any process of the same user can connect as `gui` while no GUI is connected and receive that stream.

This is accepted. A process running as the user can already read every keyboard the udev rule covers whenever it isn't grabbed (ADR 0008), and can trace the user's other processes, the service included. The uid check keeps other users out, and the one-GUI rule means a stray client is noticed: the real GUI then gets `busy` and says another program is connected. Checking the peer's executable path wouldn't help: a same-user process can fake it.

## Rejected options

| Option | Why not |
|---|---|
| **D-Bus** (session bus, `zbus`) for GUI ↔ service | The service uses the session bus anyway (tray, notifications, logind, KWin), but every session-bus client could call the service and watch its signals; limiting the key stream to one GUI means tracking unique names by hand. The fixed hello and frames on our own socket are simpler to make version-proof, and work on a desktop with a broken session bus. |
| **Newline-delimited JSON** (the spike's line approach, made safe) | Works, but a length prefix states the size before the payload, so a bad or huge message is rejected without buffering it. |
| **`postcard`** (compact binary) instead of JSON | Smaller frames, but the streams are a few hundred events per second at most, and JSON can be read in a debugger or with `socat`. Both sides share the Rust types, so JSON costs nothing in safety. |
| **Socket activation** by systemd | The GUI starts the service with `systemctl --user start` already (§6.3); activation would start the full service just because a client probed the socket, e.g. after the tray's *Quit*. |
| **Checking the peer's executable** to recognise the real GUI | A process of the same user can fake it, so it would only suggest a protection that isn't there. |

## Consequences

- The hello line is the one thing that must never change. A test asserts its exact bytes.
- Every GUI action is a request with an id and a typed result, which also gives the headless GUI tests a fake service to talk to (ADR 0012).
- The IPC side runs apart from the engine and the readers (ADR 0016), so a slow or stuck GUI never delays input.
- The `ipc` crate's message list grows with each milestone. Within one release both sides match, so adding a message needs no compatibility code.

## Amendments

### 2026-11-29
From ROADMAP M1 steps 4 and 6, with the author's agreement:
- **The CLI may send every request but the keystroke streams** (it used to be status, pause and resume only): *Reset* of a broken file, selecting a profile, choosing a slot's preset. Until the GUI exists (ROADMAP M4) they are the only way to do these without editing files, and none of them carries keystrokes. `input-configurator-service reset | profile | preset` send them.
- **Streams:** `subscribe { inputs, outputs }`, GUI only, ends when the GUI disconnects. Input events name the slot and the input id (`side12/KEY_1`, `main/REL_WHEEL+`, one per wheel notch; pointer motion isn't streamed); output events the slot and the code the virtual device sent. While inputs are subscribed, the reader also reads nodes that aren't grabbed and passes their events on as observations the engine never acts on, so press to find works on every input. The engine's queue to the IPC side holds 1,024 events and the GUI's connection queue 1,024 more; when either is full, events are dropped and the GUI gets one `stream-overflow`.
- **Status** also carries the active profile, each device's preset (marked temporary or missing) and the configuration files that can't be used.

### 2026-12-03
From ROADMAP M3 steps 3 to 5, with the author's agreement:
- **The GUI recorder** (`SPEC.md` §5.1 Macros), GUI only: `start-recording` (the recorder options come from the settings), `stop-recording`, answered with `recorded { macro-toml }` (the steps as a macro file's text with an empty name, the click that pressed *Stop* dropped), and `record-focus { focused }` for "Ignore input while this window has focus". A recording that ends without its *Stop* (pause, the emergency stop, the service stopping, the 10-minute limit) sends the event `recording-ended { macro-toml, why }`; one that ends because the GUI went away is discarded.
- **Quick record** (`quick-record`) starts a quick recording or stops the one running and saves it, as the tray's *Record macro* will; it's refused while the GUI records. **`cursor`** answers the cursor position in logical pixels through the KWin bridge (ADR 0017), or an error outside KDE. The CLI may send both (`input-configurator-service record | cursor`): neither gives it keystrokes, since a quick recording goes to a macro file.
- **Status** also carries whether a recording runs (`quick` or `gui`, for the tray's recording state) and the screen layout from the KWin bridge.

### 2026-12-03 (configuration)
- **Configuration requests (ADR 0022):** `config` answers every item file (`path`, `version`, `text`, `problem`, `last-good`); `apply` carries one user action (`label`, an opaque `focus`, and `changes`: `path`, `base` version or none, new `text` or none to delete) and answers each path's new version; `undo` and `redo` answer the step's `label` and `focus`. A file's version is a 64-bit FNV-1a hash of its bytes (`ic_ipc::version`), so both sides compute it. The `config-changed` event carries the changed items and the removed paths, after the GUI's own batches, undo and redo, hand edits and quick record.
- **Errors** gain the codes `conflict` (a file changed since the version given; `paths` names them), `invalid` (a new text can't be loaded, or the path isn't an item) and `empty` (nothing to undo or redo), and a `paths` list.
- **The CLI** may read `config` but not send `apply`, `undo` or `redo`: the history is the GUI's.
- *Reset* of a broken file is now an undo step too (`SPEC.md` §5.2 Emergency stop and failures).

### 2026-12-03 (capture)
From ROADMAP M4 step 1, key capture (`SPEC.md` §5.2 Keys and keyboard layout):
- **`capture { on }`**, GUI only: a key field starts or stops listening. While it listens, the keys of the nodes capture takes (the keyboard nodes it grabs, and the keyboard keys of the nodes with pointer axes it only reads) reach the GUI as `stream` `input` events (`slot`, `input` as in press to find, `value` 1 or 0), whether or not the GUI subscribed to the inputs stream; when it did, each event comes once.
- **`capture-ended { timed_out }`**: capture ended by itself, after 10 s (`timed_out`), or with a full release or a suspend. Not sent when the GUI stopped it.
- **A GUI disconnect** ends capture's grabs at once, including grabs still waiting for the captured keys to be released after the field stopped listening.

### 2026-12-04 (slots and listing)
From ROADMAP M4 step 1, the Devices tab's slot actions and *Show all devices* (`SPEC.md` §4.2):
- **`forget-slot { slot }`**, GUI only (`<type-id>/<slot>`): *Forget this slot*. Refused (`not-allowed`) while a device fills the slot, and (`invalid`, `paths` naming them) while a profile, or a device-settings file that must move, can't be read. Otherwise the service deletes the slot's device settings, its state and its profile entries; moves the slots above it down one place (device settings, state, profile entries, slot memory, kept virtual pads, temporary presets) unless one of them is connected; destroys the slot's kept virtual pad; deletes the type file of a type left with no slot, no preset and no shipped definition. It answers `applied` with the files' new versions and sends `config-changed` and a fresh `state`. It is one undo step (ADR 0022 amendment of this date).
- **`release-controller { slot }`**, GUI only: *Release this controller*. Destroys the slot's kept virtual pad; the slot keeps its settings and profile entries. Refused (`not-allowed`) while a device fills the slot or when no virtual pad is kept for it. Not an undo step. Answers `status`.
- **`all-devices`**, answered with `all-devices { devices }`: each device the list hides that has an event node, as `{ name, label, kind, node }`. `kind` is `own` (the app's own virtual devices, recognised by their `phys` under `/devices/virtual/`, never by VID:PID, since virtual pads reuse `045e:028e`), `other` (other programs' virtual devices) or `non-input` (physical nodes that aren't keyboard, mouse or joystick nodes). `label` says what an own device is ("Virtual device of Razer Naga Trinity (Input Configurator)", "Virtual pad for keyboard and mouse output (Input Configurator)", "Macro pointer (Input Configurator)"); for the others it is the name. `node` is the event node's name (`event7`), for display. All are read-only. **The CLI may send it**: it is read-only and carries no keystrokes (`--list --all` already prints the same devices).
- **Status** also carries `kept-pads`: the slots whose virtual pad is kept while their real pad isn't connected. They are known slots (`SPEC.md` §4.2).

### 2026-12-04 (status details)
From ROADMAP M4 step 1, what the Devices tab shows next to a device's status (mockup v4):
- **Each device's status** also carries `player` (its virtual pad's player number: the existing virtual pads in creation order), `panel` (the panel in use, a definition variant, for a device with panels), `dpi` (the DPI the mouse was last set to or read at, once known) and `no-access` (a node couldn't be opened for lack of access: its status is `Error: no access to <node>`, and the GUI offers *Fix device access*, `SPEC.md` §6.3). All default when absent.
- **`set-panel { slot, variant }`**, GUI only: the panel in use picked in the window (`SPEC.md` §5.2 Naga side panels), saved in the state file like a swap report's. A variant marked unsupported (the 2-button panel) is refused. Answers `status`.
- **`set-dpi-stage { slot, stage }`**, GUI only: puts a connected mouse on one of its stages now, as a *Set DPI stage* button would (until the next DPI action or preset change, `SPEC.md` §5.1 DPI). Answers `status`.
- **`set-temporary-preset { slot, preset }`**, GUI only: makes a preset a connected slot's temporary preset, as a *this device's preset → X* button would; the profile doesn't change (`SPEC.md` §5.1 Profiles: the copy of a shared preset that is active only as a temporary preset). Answers `status`.

### 2026-12-04 (generic definitions)
From ROADMAP M4, generic definitions (`SPEC.md` §6.5 Device definition, ADR 0018 amendment of this date):
- **`definitions`**, answered with `definitions { types }`: each generic type the service knows, with a connected device or a usable type file, as `{ type-id, toml }`, sorted by type id. `toml` is the definition in the type file format (`ic_definitions::Definition::parse` reads it): a connected device's codes merged into its type file's, or the type file alone. Shipped types aren't listed (the GUI embeds them). A type whose file can't be read and has no last good version isn't listed. **The CLI may send it** (`input-configurator-service definitions`): it is read-only and carries no keystrokes.
- **`definitions-changed { types }`**: the whole new list, pushed when it changes: a generic device connects or goes away, a type file is written, grown, deleted or edited by hand. The whole list rather than a diff: it is small, and the GUI replaces what it has.
- **Type files also come in `config-changed`**, like any item file, when the service writes, grows or deletes one; they are never part of an `apply` answer or an undo step (ADR 0022 amendment of this date). *Forget this slot* still deletes the type file of a type left with nothing, but after its step, not in it.

### 2026-12-07 (export, import and backups)
From ROADMAP M4 step 5 (`SPEC.md` §5.1 Export and import, Backups; ADR 0022: the merge rules run in the GUI, the service writes). An export isn't a request: the GUI writes the `.icx` itself, from the configuration it has, to the folder the user picks.
- **`backups`**, answered with `backups { backups }`: each `.icx` file in `backups/`, newest first, as `{ file, path, kind, created, app-version, created-by, full, problem }` (`problem`: why it can't be read, e.g. a newer format). **The CLI may send it** (`input-configurator-service backups`): it is read-only.
- **`import { source, backup, changes }`**, GUI only: the items the import dialog computed, as `apply` changes (path, base version, text). The service checks them like a batch first; then, with `backup`, it saves a full `before-import-…` backup whose `created-by` is `source`'s file name (never its folder); then it writes them. Type files may be in it: the definitions of imported types the app doesn't know yet. Not an undo step: the steps that touch its files are dropped, as after a hand edit, and the backup is the way back. Answered with `imported { backup, versions }`, `backup` the backup's file name; `config-changed` follows. A stale base is refused (`conflict`) before any backup is saved.
- **`restore { file }`**, GUI only, a file name in `backups/`: refused (`not-allowed`) for a file from a newer version or one that isn't a full backup. The service saves a `before-restore-…` backup, writes the restore marker, replaces every profile, preset, macro and device-settings file with the backup's (its unreadable files back unchanged, type files it brings written where none exists), puts back the profile order (all of `settings.toml` from a before-update backup), selects its active profile, then removes the marker. A marker still there at start runs the restore again, without a second backup. Answered with `restored { backup }`; `config-changed` and a fresh `state` follow.

### 2026-12-08 (tray)
From ROADMAP M4 step 6 (`SPEC.md` §7.10, ADR 0003): two events for the GUI.
- **`show-tab { tab }`**: the tray's *More profiles…* while a GUI is connected (`profiles`): the window comes to the front on that tab, as leaving the current tab does (unsaved macro changes ask first). With no GUI connected, the service starts one with `--tab profiles`; a second launch passes its tab to the first through the single-instance socket (`raise <tab>`).
- **`quit`**: the tray's *Quit*. The GUI closes without asking and doesn't start the service again; an unsaved macro draft stays in its recovery file. The service waits up to 2 s for the GUI to disconnect, then stops as on SIGTERM.
