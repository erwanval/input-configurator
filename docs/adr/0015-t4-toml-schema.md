# ADR 0015: T4 — the configuration schema: one format version, kebab-case keys, item files whose path is their identity

- **Status:** Accepted (2026-11-28).
- **Related:** `SPEC.md` §4.2, §5.1 (Remapping model, Macros, Profiles, Export and import, Backups, DPI), §5.2, §6.5; `ROADMAP.md` T4, M1, M3, M4, M5; ADRs 0007 (TOML), 0009 (type and slot), 0013 (T2), 0016 (T5), 0018 (T7); examples in `docs/examples/config/`.

## Context

`SPEC.md` §6.5 fixes the concepts and the storage rules; this ADR fixes the exact schema. Constraints from the spec and ADR 0007:
- One file per item, named by its id, in a folder per kind (per type for presets); **the path alone gives an item's id, type and slot**, and item files don't contain them; only `<id>.toml` files with a valid id are loaded.
- **Strict keys:** an unknown key makes a file broken, a missing key takes its default (except `version` and `name`); every schema change bumps `version`.
- Rewrites keep hand-written comments and formatting where possible (`toml_edit`).
- An `.icx` is one TOML document; a full backup also carries the active profile, the profile order, unreadable files, and (before an update) the app settings.
- A file from a newer format is unreadable and shown as "made by a newer version", not as damaged.
- Macro files must stay readable (ADR 0007 consequence).

## Decision

### General rules
- **One format version** for every kind of file and for `.icx`: the integer `version`, at the top of each file, currently `1`. Any schema change to any kind bumps it. One number means a backup or an export has one version to check, and "made by a newer version" has one meaning.
- **Keys are kebab-case** (`start-dpi-stage`), as in Cargo files. Enumerated values are kebab-case strings (`"toggle-turbo"`).
- **Codes and input ids are strings**: evdev names (`"KEY_LEFTCTRL"`, `"BTN_SOUTH"`) and input ids (`"side12/KEY_1"`, `"main/REL_WHEEL+"`, `SPEC.md` §6.5). An unknown code name makes the file broken. An input id the type's definition doesn't have is kept and marked in the GUI (`SPEC.md` §5.2 Emergency stop and failures).
- **Ids** created by the app are lowercase UUIDs (v4). Any `<id>` matching `SPEC.md` §6.5 works. `none` and `none-except-global-buttons` are reserved and can't be item ids ("file name not usable").
- **Durations** are integer milliseconds in keys ending in `-ms`. A fixed value is a number, a random range a two-element array: `interval-ms = 100` or `interval-ms = [90, 110]`.
- **Errors vs warnings:**
  - A file is **broken** when it isn't valid TOML, has an unknown key, a key of the wrong type, an unknown enumerated value or code name, or lacks `version` or `name`. The error names the key and line (from `toml_edit`'s spans).
  - A value **out of its range** (an interval below the action's minimum, a press point of 95 %) or a behaviour the action doesn't allow is **clamped**, or set to Normal, and shown with a warning marker, like a name that breaks the name rules (`SPEC.md` §6.5). The GUI never writes such values, so only a hand edit produces them, and clamping keeps the device usable.

### Folder layout (`~/.config/input-configurator/`)
```
settings.toml
profiles/<id>.toml
presets/<type-id>/<id>.toml
macros/<id>.toml
device-settings/<type-id>/<slot>.toml     # <slot> is the slot number: 1.toml, 2.toml
types/<type-id>.toml                      # stored generic definitions (ADR 0018)
backups/*.icx
```
Outside it: `$XDG_STATE_HOME/input-configurator/state.toml` (state), macro draft recovery files, the restore marker, and the migration marker; `$XDG_RUNTIME_DIR/input-configurator/` holds the slot map, each mouse's own DPI and the crash-loop guard's files (ADR 0016).

### Mappings (presets and Global buttons)
A mapping is a table keyed by input id. Fields:

| Key | Values | Default |
|---|---|---|
| `action` | `default`, `disabled`, `key`, `mouse-button`, `wheel`, `controller`, `macro`, `dpi`, `profile`, `preset` | `default` |
| `keys` | for `key`: the codes in press order, modifiers first (`["KEY_LEFTCTRL", "KEY_C"]`) | — |
| `button` | for `mouse-button` (`"BTN_EXTRA"`) and `controller` (`"BTN_SOUTH"`, `"ABS_Z"` for LT, `"ABS_HAT0Y-"` for d-pad up) | — |
| `direction` | for `wheel`: `up`, `down` | — |
| `macro` | for `macro`: the macro id | — |
| `mode` | for `dpi`: `set`, `next`, `previous`, `hold`; for `profile`: `fixed`, `next`, `previous`, `cycle`; for `preset`: `fixed`, `cycle` | — |
| `stage` | for `dpi` `set` and `hold`: the stage number, from 1 | — |
| `target` | for `profile` `fixed`: a profile id; for `preset` `fixed`: a preset id of the same type, `none` or `none-except-global-buttons` | — |
| `targets` | for `cycle`: the list, in order | — |
| `behaviour` | `normal`, `toggle`, `turbo`, `toggle-turbo` | `normal` |
| `interval-ms` | the turbo interval, or for a macro the pause between loops | 100, or 0 for a macro |
| `press-point` | for a trigger: percent of travel, 10–90 | 50 |

A mapping with only defaults is *Default* with *Normal*, which isn't a changed mapping (`SPEC.md` §5.2); the app removes it instead of writing it.

### Preset (`presets/<type-id>/<id>.toml`)
```toml
version = 1
name = "Action games"
start-dpi-stage = 2               # optional; absent = the mouse's own DPI

[mappings."side12/KEY_1"]
action = "key"
keys = ["KEY_LEFTCTRL", "KEY_C"]
behaviour = "turbo"
interval-ms = [90, 110]
```

### Profile (`profiles/<id>.toml`)
```toml
version = 1
name = "Ember Knights"

[entries]                          # "<type-id>/<slot>" = preset id or "none-except-global-buttons"
"razer-naga-trinity/1" = "8c1d…"
"xbox-one-controller/2" = "1f4b…"
```
A slot with no entry is on No preset. An entry pointing at a preset that doesn't exist is "Preset missing" (`SPEC.md` §5.2 Profiles and state). An entry key that isn't `<type-id>/<number>` makes the file broken.

### Device settings (`device-settings/<type-id>/<slot>.toml`)
```toml
version = 1
name = "Guest pad"                 # optional
dpi-stages = [800, 1800, 3200]     # optional; absent = the automatic first stage (SPEC §5.1 DPI)

[global-buttons."main/BTN_EXTRA"]  # same fields as a preset mapping
action = "dpi"
mode = "hold"
stage = 1
```
`name` is optional here (the slot's default name is generated). The file is deleted when everything in it is at its default (`SPEC.md` §6.5).

### Macro (`macros/<id>.toml`)
Steps are an **array of inline tables, one step per line**, so a macro reads as a list:
```toml
version = 1
name = "Dash combo"
allow-unsafe = false
delay-mode = "per-step"            # or "same-for-all"
same-delay-ms = 50                 # used by "same-for-all"; per-step delays are kept for switching back

steps = [
  { type = "key-down", key = "KEY_LEFTSHIFT", delay-ms = 10 },
  { type = "key-tap", key = "KEY_D", hold-ms = 30, delay-ms = [40, 60] },
  { type = "key-up", key = "KEY_LEFTSHIFT", delay-ms = 0 },
  { type = "click", button = "BTN_LEFT", hold-ms = 30, position = [1200, 640], delay-ms = 100 },
  { type = "move-to", x = 1200, y = 640, delay-ms = 0 },
]

[screen-layout]                    # only when a step has an absolute position
width = 3840
height = 1080
screens = [
  { x = 0, y = 0, width = 1920, height = 1080, scale = 1.0 },
  { x = 1920, y = 0, width = 1920, height = 1080, scale = 1.0 },
]
```
Step types and their fields (all have `delay-ms`, default 0):

| `type` | Fields |
|---|---|
| `key-down`, `key-up` | `key` |
| `key-tap` | `key`, `hold-ms` (default 30) |
| `mouse-down`, `mouse-up` | `button` |
| `click` | `button`, `hold-ms` (default 30), `position = [x, y]` (optional, from "cursor position on clicks") |
| `controller-down`, `controller-up` | `button` |
| `controller-press` | `button`, `hold-ms` (default 30) |
| `wheel` | `direction` (`up`, `down`), `notches` (default 1) |
| `move` | `dx`, `dy` (relative units) |
| `move-to` | `x`, `y` (logical pixels) |
| `delay` | none (only its `delay-ms`) |

### Settings (`settings.toml`)
```toml
version = 1
profile-order = ["8c1d…", "2a77…"]
profile-sort = "custom"            # or "a-z"
quick-record = { keys = ["KEY_LEFTCTRL", "KEY_LEFTALT", "KEY_R"] }   # or { type = "logitech-g910", input = "hidpp/MR" }; absent = none
notify-recording = true
tray-icon = true
close-keeps-running = true
record-ignore-own-window = true
record-mouse-movement = false
record-cursor-position = false
show-all-devices = false
check-updates = true
notify-profile-switch = true
notify-dpi-change = false
theme = "system"                   # or "light", "dark"
```
Every key is optional and its default is the one `SPEC.md` gives. "Start remapping when I log in" isn't stored (§6.5).

### State (`$XDG_STATE_HOME/input-configurator/state.toml`)
```toml
version = 1
last-profile = "8c1d…"
paused = false

[slots."razer-naga-trinity/1"]
variant = "side7"                  # the panel in use (SPEC §5.2 Naga side panels)
pointer-hint-shown = true
```
`variant` holds the selected variant of any definition with variants, not only the Naga's.

### Runtime files (`$XDG_RUNTIME_DIR/input-configurator/`)
Each has `version` and `session` (the logind session id); a file of another session or version, or unreadable, is ignored (`SPEC.md` §4.2 rule 5).
- `slots.toml`: per type, which serial or USB port path filled which slot, and the serials found unusable this session.
- `dpi.toml`: each mouse slot's own DPI.
- `running` and `abnormal-exits.toml`: the crash-loop guard (ADR 0016).

### Export and backups (`.icx`)
An item's section has exactly the keys of its file, minus `version`; its id, type and slot come from the table path, as in the folder layout:
```toml
version = 1
kind = "export"                    # export | before-import | before-restore | before-update
created = 2026-11-28T14:03:00Z
app-version = "0.4.0"
created-by = "friends.icx"         # backups: what triggered it (shown in the Backups list)
keyboard-layout = "fr"             # XKB layout(variant); absent when it couldn't be read

full = true                        # full backups only, with the three keys below
active-profile = "8c1d…"
profile-order = ["8c1d…", "2a77…"]
profile-sort = "custom"

[profiles."8c1d…"]
name = "Ember Knights"
[profiles."8c1d…".entries]
"razer-naga-trinity/1" = "5e0f…"

[presets."razer-naga-trinity"."5e0f…"]
name = "Action games"
[presets."razer-naga-trinity"."5e0f…".mappings."side12/KEY_1"]
action = "key"
keys = ["KEY_LEFTCTRL", "KEY_C"]

[macros."b9a2…"]
# … the macro file's keys

[device-settings."razer-naga-trinity".1]
dpi-stages = [800, 1800]

[types."razer-naga-trinity"]       # every exported type's definition (ADR 0018), shipped ones included
drawing = """<svg …>…</svg>"""      # its drawing, when it has one
# … the definition's keys

[settings]                         # before-update backups only
# … the settings file's keys

[unreadable."presets/razer-naga-trinity/0d3c….toml"]   # full backups: files the app couldn't read, unchanged
content = """…"""                  # or content-base64 = "…" when the file isn't UTF-8
```
On import, a shipped definition wins over the file's (`SPEC.md` §5.1 Export).

### Migrations
- Each format bump ships one migration per kind, `vN → vN+1`, written against `toml_edit` documents so comments survive. Kinds a bump doesn't touch get an identity step that only rewrites `version`.
- **When:** at the first start of a new version, after the old service wrote the before-update backup (`SPEC.md` §5.1 Backups), the new service migrates every older file, in the safe write order (§6.5), before applying the profile. A file whose migration fails is treated as broken and left as it was.
- **Rollback:** the service writes a migration marker in `$XDG_STATE_HOME/input-configurator/` (old and new version, the backup's file name) before migrating, and removes it once the update is kept. The updater's rollback (`SPEC.md` §6.3) restores that backup when the marker is there.
- **Older files in an `.icx`** are migrated in memory on import; newer ones are refused (`SPEC.md` §5.1 Import).
- **Renamed input ids** (ADR 0018 `aliases`) are applied by the same mechanism.

### Rewrites that keep comments
To save an item, the service loads the existing file as a `toml_edit` document, serialises the new value into a fresh document, and merges it in key by key: unchanged values keep their formatting and comments, changed values are replaced in place, new keys are appended, removed keys are deleted. If the merge fails, it falls back to a clean rewrite (ADR 0007).

## Rejected options

| Option | Why not |
|---|---|
| **A version per kind** | An `.icx` bundles every kind, so it would need a version per section, and "made by a newer version" would depend on which section is newer. One number is enough for a personal project's pace of change. |
| **snake_case keys** | Either works; kebab-case matches Cargo and most hand-edited TOML users meet. |
| **Ids and types inside item files** | The spec makes the path the only source (`SPEC.md` §6.5), so a copied file can't disagree with its path. |
| **Nested tables for actions** (`action = { kind = "key", keys = […] }`) | Inline tables must fit on one line in TOML 1.0, and a nested `[mappings.x.action]` table doubles the headers. Flat fields under the mapping read better. |
| **`[[steps]]` tables for macros** | Four or five lines per step; a 50-step macro becomes 250 lines. One inline table per line keeps it a readable list. |
| **Out-of-range values make a file broken** | A typo in a turbo interval would turn a whole preset off. Clamping with a warning keeps the device working and still tells the user. |
| **Lazy migration** (migrate a file only when it's next written) | Files in two formats would coexist, and a rollback couldn't tell which ones the new version had touched. |

## Consequences

- The `model` crate (ADR 0013) holds these types with `deny_unknown_fields`, the clamping rules, the migrations and the merge-rewrite.
- The example files (`docs/examples/config/`) cover the three reference devices; M0's tests load them, so they can't drift from the code.
- **To check in M1:** the merge-rewrite keeps comments and key order through the GUI's common edits (one mapping changed, added, removed).
- **To check in M5:** a migration from the previous release's files, and the rollback with the migration marker.

## Amendments

### 2026-11-29
From building the `model` crate (ROADMAP M1, step 1), with the author's choices:
- **Fields and actions:** a field the mapping's action doesn't use (`keys` on a `mouse-button` action, `stage` with `dpi` mode `next`) makes the file broken, like an unknown key. A field the action needs (`keys` for `key`, `target` for a `fixed` mode…) that is missing makes it broken too: there's no default to take.
- **Codes by kind:** `keys` and macro key steps take keyboard keys (`KEY_*`); `mouse-button` and mouse steps take `BTN_LEFT`…`BTN_TASK`; `controller` and controller steps take a standard gamepad button, `ABS_Z`, `ABS_RZ` or a d-pad direction (`ABS_HAT0X±`, `ABS_HAT0Y±`). Another code makes the file broken. Codes are written back under their canonical name (`BTN_A` becomes `BTN_SOUTH` when that value is rewritten).
- **Clamped with a warning:** a behaviour that isn't allowed becomes Normal, including `toggle` on a macro and anything but Normal on a wheel step; *Hold for DPI stage* on a wheel step becomes Default; DPI stage 0 becomes 1; more than 10 DPI stages keep the first 10, and an empty list means none; a hold time goes into 1 ms–10 s; a wheel step of 0 notches becomes 1; an empty device-settings `name` means the slot's own name; a hand-written quick-record combination that `SPEC.md` refuses (Ctrl+Alt+Backspace, Ctrl+Alt+F1–F7) means none.
- **`"none"` as a profile entry** is the same as no entry (No preset), not a missing preset.
- **Errors** give the line, the column and the source text (``line 5, column 15 (`interval-ms = -5`): …``), which names the key; an error in a macro step also names the step ("step 3: …"), since the reported line is the array's.
- **Rewrites:** a changed value keeps the comment after it. Arrays merge element by element. A new file lists `settings.toml`'s keys with their defaults, so a hand editor sees every setting; a Global button that is *Default* with *Normal* is written as `action = "default"`.
- **Checked in M1:** writing back an unchanged example file gives the same bytes; changing, adding or removing a mapping keeps the other comments and the order (`crates/model`).
