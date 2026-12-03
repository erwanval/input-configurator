# ADR 0017: T6 — a generated KWin script reports the cursor and the screen layout to the service over D-Bus

- **Status:** Accepted (2026-11-28). To verify in M3: the KWin 6 script API names used below, `callDBus` replies with a delayed answer, and the round trip time.
- **Related:** `SPEC.md` §3, §5.1 Macros (Wayland caveat), §5.2 Macros (absolute positions, screen layout check), §5.1 Import (keyboard layout check), §5.2 Keys and keyboard layout; `ROADMAP.md` T6, M3, M4; ADRs 0005, 0016 (T5); `spikes/README.md` (Absolute cursor on KDE Wayland).

## Context

- **Recording** absolute positions needs the cursor position at each click. Wayland doesn't give it to ordinary programs. A KWin script can read `workspace.cursorPos` (spike: about 24 ms per round trip, but that included loading a script and reading the journal, which was only a spike shortcut).
- **Playback** uses a uinput absolute pointer whose axis range is the whole screen layout; KWin maps it onto all monitors (spike: 0 px error). It must be recreated when the layout changes, so the service needs the layout and its changes.
- The spec fixes the lifecycle: the service loads its KWin script over D-Bus when it starts and unloads it on exit; nothing is installed in KWin and nothing is left behind (§5.1 Macros).
- Outside KDE, absolute steps don't run and the GUI greys them out (§5.2 Macros).
- The keyboard layout used for key labels and the import check is "the first layout in KDE's list" (§5.2 Keys and keyboard layout).
- KWin's scripting D-Bus interface (`org.kde.KWin`, `/Scripting`, `org.kde.kwin.Scripting`) has `loadScript(path, pluginName)`, which returns an id whose object `/Scripting/Script<id>` has `run()`, and `unloadScript(pluginName)`. Scripts can call D-Bus methods with `callDBus(service, path, interface, method, args…, callback)`, and the callback receives the reply.

## Decision

### The script and its channel
- **The service generates the script at start** into `$XDG_RUNTIME_DIR/input-configurator/kwin-bridge.js`, with the service's own **unique D-Bus name** (e.g. `:1.234`) written into it. The script calls only that name, so the service needs no well-known bus name, and a stale script from an earlier run talks to a name that no longer exists.
- **Loading:** if `org.kde.KWin` is on the session bus, the service first calls `unloadScript("input-configurator-bridge")` (a leftover from a crash), then `loadScript(path, "input-configurator-bridge")` and `run()`. On a clean exit it calls `unloadScript`. If KWin restarts (its name changes owner), the service loads the script again.
- **The service exports one object** on its unique name, `/bridge`, interface `org.inputconfigurator.Bridge1` (an interface name, not a bus name), with three methods. It accepts calls only from the current owner of `org.kde.KWin`, checked against the message's sender.
  - `Layout(screens)`: the script sends the layout once at start and again on every layout change (`workspace.screensChanged` and `workspace.virtualScreenGeometryChanged`). Each screen has its position and size in logical pixels and its scale.
  - `WaitRequest() → request`: the script's **long poll**. The service holds the reply until it needs something, then answers `cursor`; after 20 s it answers `none`. The script's callback acts on the answer and calls `WaitRequest` again.
  - `Cursor(x, y)`: the script's answer to a `cursor` request, read from `workspace.cursorPos`.
- **Recording a click position:** when the recorder needs a position (the option is on and a click arrives), the service answers the pending `WaitRequest` with `cursor` and stores the `Cursor` reply on that click step. Expected cost: two D-Bus messages, about a millisecond. When nothing is recording, the only traffic is one poll every 20 s.

### The absolute pointer and the layout
- The absolute pointer's axis range is the layout's bounding box in logical pixels (`SPEC.md` §5.2 Macros), as in the spike.
- On a `Layout` call that changes the bounding box, the service recreates the absolute pointer if it exists (`SPEC.md` §5.2 Virtual devices) and re-checks the macros of the active configuration against the new layout (§5.2 screen layout check).
- A macro's stored layout (§6.5, ADR 0015) is the `Layout` data at recording or creation time.

### Outside KDE, or without the script
- **No KWin on the bus, or loading fails:** the service reports "no cursor bridge" to the GUI. Absolute steps don't run (notification), and the GUI greys out the absolute step type and the "cursor position on clicks" option with a tooltip (§5.2 Macros).
- **The script stops answering** (no `WaitRequest` for 30 s while KWin is present): the service reloads it once and reports the bridge missing if that fails.

### Keyboard layout (GUI side)
- The GUI reads the layout list from KDE's keyboard daemon (`org.kde.keyboard`, `/Layouts`, `getLayoutsList`) and takes the first entry, layout and variant. If that call fails, it reads `LayoutList` (and `VariantList`) from `~/.config/kxkbrc`.
- Outside KDE, it uses the first layout of the keymap the compositor gives its window (the XKB keymap's first group name). If that can't be read, labels fall back to US names and the import check is skipped (§5.1 Import).
- It reads the layout once at start (§5.2 Keys and keyboard layout).

## Rejected options

| Option | Why not |
|---|---|
| **The script pushes every cursor move** (`cursorPosChanged`) | A gaming mouse moves the cursor up to 1,000 times a second: a D-Bus message each time, all day, for a position needed only at clicks while recording. |
| **A short script loaded for each click** | About 24 ms per click (the spike's round trip), and the cursor may have moved by the time it runs. |
| **The spike's journal output** (`console.info`) | It goes to the system journal, which other programs can read, and parsing logs is fragile. |
| **A well-known bus name for the service** | Not needed: the script is generated with the unique name. It would also have to be a reverse-domain name, which the project doesn't own. |
| **Reading the layout through KScreen or `wl_output`** | KScreen is a second KDE interface for the same data, and `wl_output` would make the service a Wayland client. The script already runs inside KWin and sees the logical coordinates the absolute pointer uses. |
| **Installing the script as a KWin package** | Leaves files behind in the user's KWin configuration; the spec says nothing is installed (§5.1 Macros). |

## Consequences

- The service depends on KWin's scripting API, which can change between Plasma versions. The script is small, and its failure modes degrade to "absolute positions unavailable", never to wrong positions.
- No KDE-specific code is in the engine: it only sees "cursor at (x, y)" and "layout changed".
- **To verify in M3** (in the virtual KWin, ADR 0012, then on the reference machine): the KWin 6 names (`workspace.cursorPos`, `workspace.screens`, `workspace.screensChanged`, `workspace.virtualScreenGeometryChanged`, each output's `geometry` and `devicePixelRatio`); that a `callDBus` callback gets a reply held back for 20 s without KWin timing it out (QtDBus's default call timeout is 25 s); the round trip time; logical coordinates at scales other than 100 % (already an M3 check).

## Amendments

### 2026-12-03
From ROADMAP M3 step 3, with the author's agreement:
- **The M3 checks passed** in the Nobara KDE, Bazzite KDE and Fedora KDE test VMs (Plasma 6, scenario `kwin-bridge`; facts in `spikes/README.md`, Absolute cursor on KDE Wayland): the KWin 6 names above exist; the script is run with `run()` on `/Scripting/Script<id>` (interface `org.kde.kwin.Script`); a `callDBus` reply held for 20 s still reaches its callback; a cursor read takes about 1–1.5 ms; at 150 % the layout and the positions are in logical pixels. A real multi-screen layout at a scale other than 100 % is still to see on hardware.
- **Values travel as short strings,** so nothing depends on how KWin's scripting turns JavaScript values into D-Bus types: `Layout("x,y,w,h,scale;…")`, one group per screen in logical pixels, and `Cursor("x,y")`. `WaitRequest` answers `cursor` or `none`.
- **The status** shows the layout from the bridge ("screens: 3840×1080: …"), or that it's unknown, in which case macros with absolute positions don't run.
