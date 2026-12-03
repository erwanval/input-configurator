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
