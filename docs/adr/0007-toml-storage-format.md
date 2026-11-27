# ADR 0007: TOML for configuration files and the `.icx` export

- **Status:** Accepted (2026-11-22). Records a decision already applied in `SPEC.md` §6.5. The reasons for rejecting the other formats were written after the fact and confirmed by the author. The exact schema is fixed in roadmap item T4.
- **Related:** `SPEC.md` §5.1 (Export, Import, Backups), §6.5; `ROADMAP.md` T4.

## Context

Presets, profiles, macros, device settings and app settings are stored as files under `~/.config/input-configurator/`. A full or partial export is a single `.icx` file that friends exchange. Requirements (`SPEC.md` §6.5):
- human-readable, easy to back up and share;
- users never *need* to edit the files, but they may. The service reloads hand edits live;
- when the service rewrites a hand-edited file, it keeps comments and formatting where possible;
- a `version` field and a migration rule (T4).

## Decision

**TOML**, through `serde` for reading and `toml_edit` for rewrites that keep comments and formatting. One file per preset, profile, macro and physical device, plus `settings.toml`. An `.icx` export is one TOML document that bundles the chosen items.

## Rejected options

| Option | Why not |
|---|---|
| JSON | No comments, and noisy to edit by hand. |
| YAML | Indentation-sensitive and has implicit typing surprises (e.g. `no` read as false), so hand edits break easily. |
| RON | Close to Rust, but unfamiliar to most users who would open the file. |
| SQLite or another binary store | Not human-readable, can't be edited by hand, and harder to share as a single file. |

## Consequences

- The files are readable and editable in any text editor, with comments.
- Deeply nested data (macro steps) is more verbose in TOML than in JSON. T4 must check that macro files stay readable.
- Comment-preserving rewrites depend on `toml_edit`; a rewrite that can't keep the formatting falls back to a clean rewrite.

## Amendments

### 2026-11-26
- **Files are named by item id**, in a folder per kind (per type for presets), so *Reset* of a broken file keeps its id and type. Device settings are one file per slot (ADR 0009), not per physical device.
- **Runtime state** (last active profile, paused state, the Naga's panel in use, the pointer speed hint flag) is kept in `$XDG_STATE_HOME/input-configurator/state.toml`, outside the configuration folder. It isn't watched, exported or undone, and a profile switch no longer rewrites a configuration file (`SPEC.md` §6.5).

### 2026-11-27
- **Files:** generic type files are stored too, one per type (`SPEC.md` §6.5), and deleted once the type has nothing left.
- **The path is the only source** of an item's id, type and slot; item files don't contain them. Only `<id>.toml` files with a valid id are loaded.
- **Unknown keys make a file broken** (strict), since every schema change bumps `version`; missing keys take their defaults.
- **Safe writes:** fsync before and after the rename, and multi-file changes ordered so no file ever refers to a missing item; an interrupted Restore runs again at start.
