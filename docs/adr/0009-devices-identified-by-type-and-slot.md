# ADR 0009: Devices are identified by type and slot, not by unit

- **Status:** Accepted (2026-11-24). To verify in roadmap M2: that the order in which virtual pads are created is the player order games see.
- **Related:** `SPEC.md` §4.2, §5.1 Profiles (Presets tab, Export, Import), §5.2 Controllers, §6.5; `ROADMAP.md` M0, M2, M4; `docs/research/device-types-and-slots.md` (the proposal and its worked example); ADR 0005.

## Context

The earlier spec tied presets to a model but **profiles and device settings to a physical unit**, recognised by its serial (`uniq`), by "model alone" when only one unit was known, or by USB port path for identical units without a serial. Every review pass found new problems with it:

- **Serials are unreliable.** The Naga Trinity reports `00000000001A` and the Logitech wireless devices `00-00-00-00` on every unit (`spikes/README.md`, Device identity). Only the Xbox pad has a real per-unit value. The fallback rules (port path, "the one already connected keeps the settings", "a device with a serial never matches one without") kept growing.
- **Imports pointed at units that don't exist on the importing machine.** A friend's profile named *their* pad, so import needed a *Device targets* step, and placeholder devices that conflicted with the serial rule.
- **Device settings conflicted on import** in a way "Keep both" couldn't resolve.
- **Shared `.icx` files carried serials and Bluetooth addresses.**
- A second identical pad needed *Convert to…* "same model" just to reuse a preset.

Games number controllers in the order they appear, and the spec already creates virtual pads in connection order (`SPEC.md` §5.2 Player order).

## Decision

- **A device is a type plus a slot.**
  - **Type:** what the device is. A shipped device definition can list several VID:PIDs as one type when they send the same inputs (different connections of one controller). Any other device is a generic type, one per bus type + vendor + product id. Presets belong to a type, so every slot of a type sees the same presets.
  - **Slot:** the Nth connected device of a type fills slot N ("Xbox One controller 2"). Profile entries and device settings (name, Global buttons, DPI stages, Naga side panel) belong to a slot. A slot with no entry in a profile is on No preset.
- **Slot assignment:** a device takes the lowest free slot of its type. Slots never renumber while devices are connected. At service start, identical devices are numbered by USB port path. For controllers, slot order is player order.
- **No unit identity is stored or exported.** The one use of a serial is in memory, while the service runs: a pad waking from sleep goes back to the slot its serial filled.
- **Export and import** carry slots and types, never units. A profile's entries apply on the importing machine as they are. Types the app doesn't ship travel with their generic definition.
- **A Presets tab** lists every preset by type and holds *Convert to…*. Its targets are the known types (seen or imported) of the same kind.

The detailed rules are in `SPEC.md` §4.2 and §5.1.

## Rejected options

| Option | Why not |
|---|---|
| **Per-unit identity** (serial, then model alone, then USB port path) | The rules above: unreliable serials, a growing set of fallbacks, imports needing device targets and placeholders, serials in shared files. |
| **Stable slots**: remember which unit is slot N | It needs per-unit identity again, with the same problems. |
| **Hashing the unit identity in exports** | It removes the privacy problem only. The identity rules and the import targets stay, and a hash never matches on another machine anyway. |
| **Manual player order in v1** (the user orders the pads) | Applying a new order means recreating the virtual pads, which games see as controllers disconnecting. It can't be applied before a pad connects without silent placeholder pads, which are the ghost-pad problem of ADR 0001. Moved to after v1 (`SPEC.md` §5.3). |

## Consequences

- §4.2 loses its identity rules. Imports lose the *Device targets* step, placeholders and the device-settings "Keep both" case. Files hold no serial, port path or Bluetooth address.
- **The pad that connects first gets slot 1's preset**, whoever holds it. That matches the player order games use.
- **Two identical keyboards or mice can swap slots after a reboot** if, during the session, they were plugged in in a different order than their USB port order. The earlier port-path rule had the same limit.
- Two identical pads share their presets with no conversion step.
- One more GUI tab (Presets) and slot-based entries in the Profiles tab: mockup update, roadmap M4 step 0.
- **To verify in M2:** that virtual pad creation order is the order games see, both for a game already running (hotplug) and for one started afterwards. The kernel reuses the lowest free `eventN` number, and each game library enumerates devices its own way.

## Amendments

### 2026-11-24
- **Slots survive a service restart within the session.** The service keeps its slot map (which serial or USB port path filled which slot) in `$XDG_RUNTIME_DIR`: in RAM, readable only by the user, cleared at logout. This still counts as memory only: nothing unit-specific goes into the configuration or exports. Without it, an update or a crash mid-session could swap identical devices, and player order.
- **Ties at service start:** devices that share a USB port path (several pads on one xone adapter) or have none (Bluetooth) are ordered by their sysfs input number (`inputN`), expected to follow connection order (to check in roadmap M0).
- **The in-memory serial applies to every device with a usable serial**, not only controllers. A device whose slot was taken while it was away takes the lowest free slot (`SPEC.md` §4.2).

### 2026-11-26
- **A kept virtual pad whose last pad had a usable serial waits for that serial:** another pad of the type no longer takes it over, and with it the sleeping pad's slot and player number. Takeover is left to kept pads whose last pad had no usable serial, and to the virtual pad created for keyboard or mouse output alone, which belongs to no slot (`SPEC.md` §4.2 rule 3, §5.2 Controllers).
- **Device settings** no longer include the Naga's panel in use: it is state, kept outside the configuration (`SPEC.md` §6.5).
- **Forget this slot** moves the known slots above it down one place when none of them is connected, so their settings don't wait for a second device (`SPEC.md` §4.2).

### 2026-11-27
- **Known slots** include slots a device fills and slots with a kept virtual pad.
- **Player order** is the order the existing virtual pads were created; Controller 1 is the oldest. It follows slot order as long as each pad was virtualised when it connected. *Release this controller* drops a kept virtual pad whose pad doesn't come back.
- **The keyboard-only Controller 1 pad is taken over first**, before any serial or port-path match.
- **Serials:** one seen on two devices of the same type in a session is unusable for that type.
- **`$XDG_RUNTIME_DIR`** is cleared when the user's last session ends (not at every logout) and at reboot; its files carry a version and a session tag (`SPEC.md` §4.2).

### 2026-12-02
- **Player order verified for SDL3 games** in the Nobara and Bazzite test VMs (ROADMAP M2 step 7, `spikes/README.md`, Player order in SDL games): a game already running and a game started afterwards both list virtual pads in creation order, not by event number nor by sysfs path as text. A Proton game with several pads is untested: one pad on hand.

