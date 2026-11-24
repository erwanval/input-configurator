# Device types and slots: a proposal to replace per-unit device identity

Status: **approved 2026-11-24** (D1–D8 as recommended) and recorded in `SPEC.md` §4.2, §5.1, §5.2, §6.5 and ADR 0009, which are normative. This file stays as background, with the worked example. Written 2026-11-24, during the fourth spec review.

## 1. Why

Every review pass has found new problems with multiple controllers. They all come from one choice: **a profile points at a physical unit**, recognised by its serial (`uniq`), its USB port path, or "model alone" (`SPEC.md` §4.2). That choice causes:

- **Fragile identity rules.** Serials that are firmware placeholders (Naga `00000000001A`, Logitech `00-00-00-00`), port-path fallbacks, "the one already connected keeps the settings", and "a device with a serial never matches one without".
- **Imports that point at units that don't exist here.** A friend's profile names *their* pad; the import needs a *Device targets* step and placeholder devices that conflict with the serial rule (review point 4).
- **Device-settings conflicts** on import, where "Keep both" makes no sense (point 16).
- **Serials and Bluetooth addresses in shared `.icx` files** (point 28).
- A second identical pad needs *Convert to…* "same model" just to reuse a preset.

The author's idea: presets belong to a **device type**, and profiles refer to **"Xbox One controller 1", "Xbox One controller 2"**, not to a particular unit.

## 2. What the author has already decided

- **Q1. Slot = connection order.** The Nth connected device of a type is slot N. For controllers, that is also the player order (`SPEC.md` §5.2 Player order). A manual player-order override is after v1 (`SPEC.md` §5.3).
- **Q2. A type can cover several connections.** A shipped device definition may list several VID:PIDs as one type when they send the same inputs (e.g. the Xbox pad over the adapter and over a USB cable, once the M2 cable check confirms it). A generic device is one type per bus + vendor + product.
- **Q3. Device settings belong to the slot** (name, Global buttons, DPI stages, Naga side panel). They can be exported, with no serial inside.
- **Q4. "No preset" and "not in the profile" are one concept.** Picking *No preset* in the Preset menu removes that slot from the profile.
- **Q5.** An `.icx` carries the generic definition of any type that has no shipped definition, so the importer can draw and convert its presets.

Unchanged and already in the spec: presets belong to a model (now "type"); the virtual pad is an Xbox 360 pad in v1, with its identity coming from data (`SPEC.md` §5.2 Controllers).

## 3. The model

| Term | Meaning | Stored |
|---|---|---|
| **Device type** | What a device *is*: a shipped definition (e.g. "Xbox One controller", which may list several VID:PIDs) or a generic definition built from evdev capabilities (one bus + vendor + product). Has a **kind**: controller, mouse or keyboard (`SPEC.md` §5.1 *Convert to…*). | Shipped types: in the app. Generic types: one file each, so their presets keep working when the device is unplugged. |
| **Slot** | "Type T, number N". The Nth connected device of type T fills slot N. | Only as a key: `(type, N)`. No serial, no port. |
| **Preset** | Mappings for one type. Every slot of that type sees every preset of that type. | As today, keyed by type. |
| **Device settings** | Name ("Guest pad"), Global buttons, DPI stages, Naga side panel, for one slot. | One file per slot that has any. |
| **Profile** | A list of entries `(type, slot) → preset`. A slot with no entry isn't remapped (No preset). | As today, with slot keys instead of physical-device ids. |

### 3.1 Slot assignment

1. **A device that connects takes the lowest free slot of its type.** A slot is free when no connected device fills it and no virtual pad is kept for it.
2. **Slots never renumber while devices are connected.** Unplugging keyboard 1 doesn't make keyboard 2 slot 1, because its preset would change under the user's hands.
3. **A controller that sleeps keeps its slot** for as long as its virtual pad survives (`SPEC.md` §5.2 Controllers). When it wakes, it reattaches to its own slot (see D1).
4. **At service start**, devices of the same type are numbered by USB port path (D2), so the numbering survives a reboot when nothing is moved.

The common case, one device of each type, always gives slot 1, so nothing changes for it.

### 3.2 Profiles

- A profile lists slots: "Naga Trinity → Action games", "Xbox One controller 1 → Turbo A", "Xbox One controller 2 → Turbo A". A slot not listed is not remapped.
- **Assigning a preset** to a connected device in the Devices tab adds or updates its slot's entry in the active profile. Picking *No preset* removes the entry.
- The Profiles tab can add an entry for any known slot (connected or not) and remove one.
- *New profile* starts empty, except for slots with Global buttons, which get *No preset (except Global buttons)*. This keeps today's rule that a new profile is never a dead end for them (D4).
- First run: one empty "Default profile".
- Temporary device presets, cycles and "no way back" warnings work as today, keyed by slot.

### 3.3 Presets

- Presets are listed per type. Two identical pads see the same presets, so "Convert to… same model" goes away.
- Names are unique per type (today: per model).
- "Shared with …" also counts slots: the same preset on controller 1 and controller 2 in one profile is shared.

### 3.4 The Presets tab and conversion

- A new **Presets** tab lists every preset, grouped by type.
- **Convert to…** lives there. Its targets are the other **known** types of the same kind. A known type is one that has been seen, or that arrived through an import. A shipped definition never seen isn't offered.
- *Convert to…* on a preset in the Devices tab opens the Presets tab with that preset selected.
- The conversion rules themselves don't change (standard roles; the Converted / Not on the new device / New on this device preview).
- A preset of a type with no connected device can be edited from this tab, on the type's drawing (D3).

### 3.5 Export and import

- **Export:** profiles (with their slot entries), presets (grouped by type), macros, device settings per slot, and generic definitions for types the app doesn't ship (Q5). **No serial, port path or Bluetooth address**, because none is stored.
- **Import:**
  - A profile's entries refer to `(type, slot)`, so they apply here directly. "Xbox One controller 2" stays unused until a second Xbox pad connects.
  - Presets appear on every slot of their type. A preset of an unknown type makes that type known: it shows in the Presets tab and can be converted.
  - Device settings for a slot conflict with the local slot when it has any non-default setting. The only choices are *Overwrite* or *Skip* (D5).
  - The *Device targets* step, placeholder devices and "applies to the first device of that model that appears" all go away.
- Conflicts, dependencies, the keyboard layout check and backups don't change.

## 4. The author's scenario, step by step

1. Xbox pad **C1** connects: slot "Xbox One controller 1". The user creates presets P1 and P2; P1 is assigned in the active profile.
2. A second Xbox pad **C2** connects: slot 2. Its Preset menu shows No preset, No preset (except Global buttons) if it has Global buttons, P1 and P2. The user creates P3, and P3 appears on C1's menu too.
3. A DualSense **C3** connects: type "DualSense", slot 1. It has no presets yet; the user creates P4. P4 is not offered on C1 or C2. Giving C3 a preset shows the "seen as an Xbox pad" warning (`SPEC.md` §5.2 Controllers).
4. A friend exports P5 (Xbox One) and P6 (Steam Controller). On import, P5 appears on C1 and C2. P6 appears in the Presets tab under "Steam Controller", a type now known, with no device.
5. In the Presets tab, P6 can be converted to Xbox One or DualSense, and P1 to DualSense or Steam Controller.
6. If the friend's file also has a profile with "Xbox One controller 1 → P5" and "Xbox One controller 2 → P5", it applies as is: here, C1 and C2 both get P5.

## 5. What it removes from the spec

- §4.2 "Recognising a physical device": rules 1–3, the "already connected keeps the settings" rule, "a device with a serial never matches one without", and the port-path tooltip. What stays: grouping a device's nodes, USB interface numbers, never matching by name.
- §4.2 "A different connection is a different device": stays only for types that don't group their VID:PIDs (generic devices).
- §5.1 Profiles: "Converting to a device of the same model copies the preset as is".
- §5.1 Import: the *Device targets* step and its three sub-rules.
- §5.2 Controllers: "a pad is recognised by VID:PID + `uniq`".
- §6.5: the physical-device id, identity and last USB port path in device settings.
- Review points 4, 16, 28 and the middle part of 10 are resolved by the model itself.

## 6. Questions for the author

- **D1. Reattaching a sleeping controller.** When one of two identical pads wakes up, which slot does it get? With rule 3.1-1 alone it takes the lowest free slot, so two sleeping pads could swap players. Xbox pads have a real per-unit serial (`spikes/README.md` Device identity).
  **Rec:** while the service runs, remember which serial filled which slot, **in memory only**, never stored or exported, and reattach a waking pad to its own slot. A device without a usable serial takes the lowest free slot.
- **D2. Numbering at service start.** Identical devices present at start need an order.
  **Rec:** sort by USB port path, so the numbering survives a reboot when nothing is moved. Devices connected later follow connection order. The catch: plug mouse B before mouse A in a session, and after a reboot they may swap. That is rare with identical keyboards or mice, and it was already true of today's port-path rule.
- **D3. Editing a preset of a type with no device** (e.g. the imported Steam Controller P6).
  **Rec:** the Presets tab opens the type's drawing from its definition, the same way a not-connected device is edited today.
- **D4. New profiles and Global buttons.** An empty new profile would make Global buttons inactive.
  **Rec:** *New profile* adds *No preset (except Global buttons)* for every slot that has Global buttons, as today.
- **D5. Importing device settings over a slot that has its own.**
  **Rec:** *Overwrite* or *Skip* only; the bulk *Keep both for all* skips them.
- **D6. Slot names in the UI.**
  **Rec:** show the number only when a type has two or more known slots ("Xbox One controller 2"); otherwise just the type name. A user-given name ("Guest pad") replaces it, with the slot shown in the tooltip.
- **D7. Forgetting.** *Forget this device* becomes *Forget this slot*: it deletes the slot's device settings and its profile entries. A type with no slot, no preset and no definition shipped disappears from the lists.
  **Rec:** as stated.
- **D8. Should this be an ADR?** It is a choice between alternatives (per-unit identity vs type and slot) that a future session could undo without knowing why.
  **Rec:** yes, "Devices are identified by type and slot, not by unit", written once the author approves this proposal.

## 7. Impact if approved

- **`SPEC.md`:** rewrite §4.2 (identity), §5.1 Profiles (model, naming, *Convert to…*, Export, Import), §5.2 Controllers (recognition, co-op wording "per model" → "per type") and Profiles and state, §6.5 (device definition, preset, profile, device settings). Review points 5, 17 and 32, recorded earlier in this pass, need rewording but not reversing.
- **`ROADMAP.md`:** M0 device discovery ("grouped by VID:PID + serial/port"), M2 controllers ("recognised by VID:PID + `uniq`"), M4 steps 2 and 5, and M4 step 0: the Presets tab, slot names, the Profiles tab with slot entries, and removing the *Device targets* prompt.
- **ADR:** a new one (D8). ADR 0005's "one virtual pad per real pad" is unchanged.
- **`spikes/README.md`, to verify in M2:** that the order in which virtual pads are created is the order games see, both for a game already running and for one started afterwards (`eventN` numbers are reused, and each game library enumerates differently).
