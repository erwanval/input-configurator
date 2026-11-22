# ADR 0005: One virtual device per physical device

- **Status:** Accepted (2026-11-21). The exact names and ids are fixed in roadmap item T.
- **Related:** `SPEC.md` §5.2 (Virtual devices, Controllers, Presses, releases and grabs), §5.1 Macros; `spikes/README.md`; ADR 0001.

## Context

Once the service grabs a device, the desktop no longer sees it. It sees the virtual (uinput) device that the service sends events through. That has side effects:

- **KDE stores pointer settings per device**, keyed by bus, vendor, product and name. Verified in KDE's `~/.config/kcminputrc`: `[Libinput][5426][103][Razer Razer Naga Trinity]`. Output coming from a different virtual device loses the user's speed and acceleration settings for that mouse.
- **Keyboard LEDs** (Caps/Num/Scroll Lock) are set by the desktop on the virtual keyboard, not on the real one.
- **Controllers:** couch co-op needs one virtual pad per real pad, and games number players in the order pads appear.
- **Our own devices must never be read back or grabbed.**
  - The user can't read uinput keyboards and mice, but virtual **pads are readable** (joystick uaccess), and they look exactly like a real Xbox 360 pad (`045e:028e`).
  - An 8BitDo pad in XInput mode reportedly uses that same id.
- Macro mouse movement goes through pointer acceleration, so relative moves aren't in pixels.

## Decision

- **One virtual device per physical device the service emits for:** a device with a grabbed node, or one whose vendor inputs are in use (e.g. G910 G-keys, which arrive over hidraw).
  - Each has a **stable name and stable ids**, e.g. "Razer Naga Trinity (Input Configurator)". The user sets its KDE pointer settings once, and KDE remembers them separately for each mouse.
  - A physical device's nodes (e.g. the Naga's main and side-panel interfaces) share one virtual device.
- **LEDs** set on a virtual keyboard are forwarded to the real keyboard behind it.
- **One virtual pad per real pad.**
  - Created in the order the real pads connect.
  - It **survives its real pad sleeping**, so games keep the same controller and player number.
  - Once one pad of a model is virtualised, every pad of that model is, to keep player order consistent.
- **Macro mouse movement** goes through one dedicated pointer, "Input Configurator macros". The setup suggests setting it to flat acceleration. Absolute macro positions use a separate absolute pointer sized to the screen layout, recreated when the layout changes (KDE).
- **Our own virtual devices are recognised by their sysfs path** (under `/devices/virtual/`) plus a `phys` string of our own, **never by name or VID:PID**.

## Rejected options

| Option | Why not |
|---|---|
| One shared virtual keyboard and mouse for everything | All mice share one set of KDE pointer settings, and it's unclear which real keyboard gets the LEDs. |
| One virtual device per evdev node | Several virtual devices (and KDE settings entries) for one physical mouse, with no benefit. |
| Recognising our devices by name or VID:PID | Names can collide, and `045e:028e` is shared with real pads (Xbox 360, 8BitDo in XInput mode). |

## Consequences

- More virtual devices exist at once: one per remapped physical device, one per pad, plus the macro pointer and the absolute pointer.
- **Names and ids must stay stable across versions**, otherwise users lose their KDE settings for those virtual devices.
- The user configures pointer settings for each virtual mouse once. Copying them from the real device automatically is in the post-v1 backlog.
- **To verify in M1:** how KDE classifies a virtual device that has both keys and pointer axes (e.g. the Naga's), and that LED forwarding works with the G910.
