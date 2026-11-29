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

## Amendments

### 2026-11-24
- **Which virtual device sends an output:** the one of the physical device whose input triggered it, macro key and button steps included; only macro mouse moves use the macro pointer.
- **Controllers get a companion keyboard/mouse virtual device**, created the first time one of their buttons sends a key or mouse action. The virtual pad itself never sends keys or mouse events, because udev could then classify it as a keyboard too and games might stop treating it as a pad (`SPEC.md` §5.2 Virtual devices).
- **Every virtual pad is an Xbox 360 pad in v1**, whatever the real pad's model; a pad of another model (e.g. a DualSense) gets a warning before it's virtualised. To keep a later "copy the real model" virtual pad cheap (post-v1 Sony support), the virtual pad's identity (name, VID:PID, version, button labels) comes from the device definition, not the code, and one real pad maps to a group of virtual nodes (e.g. pad, motion sensors, touchpad), even though v1 creates only one (`SPEC.md` §5.2 Controllers, §5.3).
- **"Model" means device type** (ADR 0009): "every pad of that model is virtualised" applies to every pad of the same type, which can cover several VID:PIDs. Pads are told apart by slot (connection order), not by unit.
- **Capabilities and lifetime of virtual keyboards and mice:** uinput fixes capabilities at creation, so each one is created with a fixed full set (keys, mouse buttons, relative axes, hi-res wheel) and kept until its physical device disconnects or a full release. It is never recreated on a mapping change or destroyed on a profile switch, so KDE doesn't see it reconnect. The M1 check of how KDE classifies a device with both keys and pointer axes now covers every virtual keyboard and mouse.
- **Virtual pads have the standard Xbox 360 buttons and ranges**, not copies of the real pad's: the service scales real values and matches inputs by standard role, so any real pad can drive a virtual pad created before it connected. A pad with no standard roles (generic DirectInput codes) is never virtualised automatically.
- **Virtual pads also survive profile switches**, as pure pass-through when the new profile doesn't need them, so games never lose a controller on a switch. They are destroyed on a full release, or when the active profile doesn't need them while no real pad is attached (`SPEC.md` §5.2 Controllers).

### 2026-11-26
- **Identical devices:** from slot 2 on, a virtual device's name carries the slot number ("Razer Naga Trinity 2 (Input Configurator)"), so two identical mice keep separate KDE settings. The name follows the slot (ADR 0009).
- **Lifetime of the macro pointer and the absolute pointer:** each is created when an active preset or Global button uses a macro with relative moves (macro pointer) or absolute positions (absolute pointer), and kept until a full release, never created per run (`SPEC.md` §5.2 Virtual devices).

### 2026-11-27
- **LEDs in the fixed set:** the fixed capability set of a virtual keyboard or mouse includes the keyboard LEDs (`EV_LED`), since uinput passes LED changes back only if they were declared at creation. M1 checks that this doesn't change how KDE classifies a mouse's virtual device (`SPEC.md` §5.2 Virtual devices).
- **Correction:** KDE's per-device section is keyed by vendor, product and name, with no bus, as the verified example shows; names are what keep two virtual devices with the same ids apart.
- **Creation before the grab:** a virtual keyboard or mouse is created as soon as the configuration may emit through it, and the real node is grabbed only once KWin has had time to open it (settle delay measured in M1), so the first keys after a hotplug or resume aren't lost.
- **Capability allow-list:** keys, mouse buttons, every relative axis (horizontal wheel included) and LEDs; `BTN_MISC`, joystick, gamepad, tablet, `BTN_WHEEL`, `BTN_DPAD_*` and `BTN_TRIGGER_HAPPY*` codes stay out. The macro and absolute pointers have mouse buttons so udev tags them as mice. Virtual pads always have rumble and a USB bus type (`SPEC.md` §5.2 Virtual devices, Controllers).

### 2026-11-28
- **Simulated devices in test builds** (ADR 0012): a test build of the service (Cargo feature `simulated-devices`, never in release builds) treats a virtual node whose `phys` starts with `ic-sim/` as a physical device, so the test harness can feed it simulated keyboards, mice and pads. The service's own virtual devices keep their own `phys` prefix and stay ignored (`SPEC.md` §5.2 Virtual devices, §6.2).

### 2026-11-29
Checked in the test VMs (ROADMAP M1 step 3, `spikes/README.md`): every virtual keyboard or mouse, with its fixed full set including LEDs, is classified by udev as a keyboard and a mouse and by KWin as a keyboard and a pointer, never a joystick, tablet or touchpad. LED forwarding works with a simulated G910: KWin's own LED writes to a grabbed node are ignored by the kernel, so the forwarding is what keeps the LEDs right. The real G910 is in the author's M1 checklist.
