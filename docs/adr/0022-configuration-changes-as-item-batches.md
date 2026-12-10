# ADR 0022: The GUI changes the configuration by sending batches of whole item files, which the service checks, writes and keeps as undo steps

- **Status:** Accepted (2026-12-03). To check while building it (ROADMAP M4 step 1): the size of a full configuration snapshot with a few hundred items, against the 16 MiB frame limit (ADR 0014).
- **Related:** `SPEC.md` §5.1 (Profiles, Macros), §5.2 (Undo and redo, Profiles and state, Emergency stop and failures), §6.5 (Storage, Ownership, Hand edits and live reload); `ROADMAP.md` M4; ADRs 0013 (T2: pure crates), 0014 (T3: the IPC), 0015 (T4: the files), 0016 (T5: the async thread owns files and IPC).

## Context

- The service owns the configuration files and writes them; the GUI changes them only through IPC (`SPEC.md` §6.5, ADR 0014). The undo history lives in the service, so it survives the GUI closing, and one user action is one step with everything it cascades to (`SPEC.md` §5.2 Undo and redo).
- Until M4 the protocol only carried status, pause and resume, *Reset*, choosing a profile or a slot's preset, identify, the keystroke streams and recording (ADR 0014 and its amendments). The editor needs to read every item and change any of them.
- The GUI must preview what an action cascades to before it happens: the shared-preset dialog, the delete dialogs (profiles switched to No preset, buttons unbound), *Convert to…*'s four groups, an import's conflicts. Whatever computes a cascade must therefore be callable from the GUI.
- One GUI runs at a time (ADR 0014). Other writers are hand edits, imports and restores, and quick record (a new macro), all seen by the service's file watcher.
- Item files are identified by their path (ADR 0015): `settings.toml`, `profiles/<id>.toml`, `presets/<type-id>/<id>.toml`, `macros/<id>.toml`, `device-settings/<type-id>/<slot>.toml`, `types/<type-id>.toml`.

## Decision

- **Reading:** a `config` request answers the whole configuration: for each item path, its text, its **version** (a hash of the file's bytes; none for a missing file), and whether it can't be read (with why, and whether the last good version is in use). Shipped definitions and drawings aren't sent: the GUI embeds the same ones (ADR 0013).
- **Changing:** an `apply` request carries one user action: a **label** for the history and its toast ("Side 3 → Ctrl+C"), an opaque **focus** the GUI uses to show the changed item from the toast, and a list of **changes**, each a path, the version the GUI based it on (none: the file must not exist), and the new text or a deletion.
  - The service refuses the whole batch if any path's version differs from the one given (changed meanwhile by a hand edit, an import…), naming those paths. The GUI then reloads them and says so; nothing is written.
  - It checks each new text the way it loads a file (format version, schema, values; ADR 0015) and refuses the batch, naming the file and line, if one fails. It doesn't check references: a missing target already acts as *Default* (`SPEC.md` §5.2 Profiles and state).
  - It writes the batch as `SPEC.md` §6.5 *Safe writes* says: new files first, then changed ones, then deletions; each atomically; its own change events ignored; the engine reloads once, after the batch. A change that replaces a broken file keeps it as `<name>.broken` (`SPEC.md` §5.2 Emergency stop and failures).
  - It answers with the new versions, and pushes a `config-changed` event with the changed items to the GUI. Changes made elsewhere (watcher, quick record, import, restore) push the same event.
- **Rules live in the pure `model` crate** (ADR 0013): unique and generated names, what deleting a preset, a profile or a macro cascades to, conversion, the import merge. The GUI calls them to preview an action and to build its batch; the service only checks that each file is valid. Tests exercise the rules without a GUI or a service.
- **History:** the service keeps the last 100 batches in memory, each with its label, focus, and every file's text and version before and after. `undo` and `redo` re-apply the before or after texts as a batch and answer the label and focus for the toast (`SPEC.md` §5.2). When a file changes outside the GUI, the newest step that touches it and every older step are dropped, so the rest can always be undone in order (`SPEC.md` §5.2).
- **Actions that touch the service's own state** stay dedicated requests, because the service performs them and records their step itself: *Forget this slot* (the slot map, a kept virtual pad, moving slots down; its undo is refused while a slot that moved is connected, `SPEC.md` §4.2), *Release this controller*, choosing a profile or a slot's preset (state, not configuration), import, restore and backups (a backup is saved first, `SPEC.md` §5.1), *Reset* of a broken file.

## Rejected options

| Option | Why not |
|---|---|
| **One request per action** (set a mapping, delete a preset, duplicate a profile…), with the rules in the service | Dozens of requests, growing with every GUI feature, each a protocol change. The GUI needs the same rules anyway to preview cascades in its dialogs, so they would exist twice. |
| **The GUI writes the files itself** | Breaks ownership (`SPEC.md` §6.5): the service's watcher would see GUI edits as hand edits, the history couldn't live in the service, and two writers could race. |
| **Sending the whole configuration back on every change** | Conflicts would be all-or-nothing, the history would store whole copies, and every change would rewrite every file (losing hand-edit comments the rewrite keeps, ADR 0015). |

## Consequences

- The protocol grows by `config`, `apply`, `undo`, `redo` and the `config-changed` event, plus the dedicated requests above as their steps arrive (ADR 0014 amendment with M4).
- The `model` crate gains the GUI-facing rules and their tests; the service's part stays generic (check, write, history).
- A batch built from a stale snapshot is refused rather than merged: the user sees a message and the reloaded item, never a silent overwrite of a hand edit.

## Amendments

### 2026-12-04 (Forget this slot in the history)
From ROADMAP M4 step 1:
- **A *Forget this slot* step carries more than files:** besides its files' texts before and after, it keeps how the slots moved (the slot, and whether the slots above it moved down) and the forgotten slot's state (panel in use, hint flag) and slot memory. Its undo writes the files back, then moves the state, the slot memory, the kept virtual pads, the panels in use and the temporary presets back, and puts the forgotten slot's state and memory back; its redo does the forget again. A destroyed virtual pad isn't made again. Every other step stays files only.
- **Refused undo:** when the slots moved, the undo is refused while a device fills the forgotten slot's place or any slot above it, since moving them back would renumber a connected device (`SPEC.md` §4.2, rule 2); that step and every older one are dropped. The spec names "a slot that moved down"; any connected slot from the forgotten one up is refused, because the undo moves all of them. When nothing moved, the undo is never refused. A redo is refused, and the steps undone before it dropped, while the slot is connected, or a slot above it is when they move.
- **The rules are pure** (`ic_model::forget`): how a slot moves, the files a forget changes, and when its undo or redo is refused.

### 2026-12-04 (type files)
From ROADMAP M4, generic definitions: **type files (`types/<type-id>.toml`) are never part of a step.** The service writes, grows and deletes them from the rest of the configuration after each change (ADR 0018 amendment of this date), so a step that created a type's first preset holds the preset only, and *Forget this slot* no longer puts the type file in its step. A type file in a step would make its undo conflict, and drop it, as soon as a device grew the file.
