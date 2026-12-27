# ADR 0018: T7 — device definitions are TOML files with an SVG drawing; nodes are grouped by their USB or HID parent

- **Status:** Accepted (2026-11-28). To check in M0 with `--list` on the reference machine and in the test VMs: the grouping rule, the roles below and sibling nodes. To check in M1: how KDE classifies the virtual keyboards and mice with these ids. To check in M2: the xone pad's bus type and the Naga's DPI range.
- **Related:** `SPEC.md` §4.2, §4.3, §5.1 Profiles (converting), §5.2 (Default action, Virtual devices, Controllers, Naga side panels), §6.5; `ROADMAP.md` T7, M0, M1, M2, M4, M6; ADRs 0005, 0009, 0013 (T2), 0015 (T4); `spikes/README.md`; spike T0's drawings (`spikes/t0/core/assets/`); the shipped files in `data/devices/` and `data/virtual-pads/`.

## Context

`SPEC.md` §6.5 lists what a device definition holds: its VID:PIDs, its kind, USB interface → node role, its inputs (id, name, default action, position on the drawing, standard role), variants (Naga panels) and its device module. ROADMAP T7 adds: the virtual pad identity, how nodes are grouped into one device, the roles of generic devices on every bus, sibling nodes on one interface, a generic type whose vendor and product are both 0, and how the GUI renders the drawings. ADR 0005 leaves the virtual devices' exact names and ids to item T.

Facts from the reference machine (`/proc/bus/input/devices`, 2026-11-28; serials left out):
- **Naga Trinity** (`1532:0067`, bus USB): interface 0 one node (pointer), interface 1 **two sibling nodes** (one named "…Keyboard", one other), interface 2 one node (side panel). Each interface has its own HID device under the one USB device.
- **G910** (`046d:c335`): interface 0 one node (keys, LEDs), interface 1 one node ("…Keyboard"), plus HID++ on interface 1's hidraw.
- **Logitech receiver** (`046d:c534`): each paired device is a HID device **under the receiver's HID device** (`…/0003:046D:C534.000D/0003:046D:4091.000F/…`), with its own VID:PID, and `phys` ending in `/input1:2`.
- **Xbox pad over xone**: one evdev node `045e:02ea` under the adapter's GIP bus, `phys` `gip0.0/input0`, no hidraw (`spikes/README.md`). Its evdev bus type isn't recorded yet.
- An unrelated USB receiver on the reference machine has joystick handlers on its mouse interfaces: udev classification is not always what the device is.

Spike T0 drew devices from SVG files whose inputs carried `id`, `data-name`, `data-default`, `data-anchor`, `data-label` and `data-side`, parsed into paths for hit-testing. It worked in both toolkits.

## Decision

### Files
- **Shipped definitions:** `data/devices/<type-id>.toml`, with an optional drawing `data/devices/<type-id>.svg`. Generic drawings: `generic-keyboard.svg`, `generic-mouse.svg`, `generic-controller.svg`. Virtual pad identities: `data/virtual-pads/<name>.toml`. All are embedded in the binaries (ADR 0013).
- **Stored generic types:** `~/.config/input-configurator/types/<type-id>.toml` (ADR 0015), in the same format with `generic = true`, written only when the type has data (`SPEC.md` §6.5).
- Like configuration files, the **file name is the id**: no `id` key inside. Every file has `version` (the format version, ADR 0015).

### Type ids
- **Shipped:** a readable fixed name, `razer-naga-trinity`, `logitech-g910`, `xbox-one-controller`. It never changes once released (`SPEC.md` §6.5).
- **Generic:** `<bus>-<vid>-<pid>` in lowercase hex, `<bus>` one of `usb`, `bluetooth`, `i8042`, `i2c`, `host`, or `bus<hex>` for others. Example: `usb-046d-4091`.
- **Generic with vendor and product both 0:** `<bus>-0000-0000-<name>`, where `<name>` is the evdev name in lowercase, with each run of other characters turned into `-`, cut so the id stays within 64 characters, and followed by `-` and 6 hex digits of its hash when cut.
- Shipped ids never start with a bus prefix followed by hex, so the two kinds can't collide.

### Definition content (shipped)
```toml
version = 1
name = "Razer Naga Trinity"
kind = "mouse"                    # mouse | keyboard | controller
module = "razer-naga-trinity"     # optional device module
serial-unreliable = true          # its `uniq` is a placeholder (SPEC §4.2 rule 3)

# One inline table per input, one per line. It must come before the first [table] header,
# or TOML would put it inside that table.
inputs = [
  { id = "main/BTN_SIDE", name = "Button behind wheel (front)" },
  { id = "side12/KEY_1", name = "Side 1" },
]
# Optional per input: `emits` absent = the input emits its own code; `emits = []` = nothing;
# `emits = ["KEY_F1"]` = what it sends natively when the service handles it (G-keys).
# `standard` absent = its standard role is its own code; `standard = ""` = none.

[[match]]                          # one or more; several when connections send the same inputs
bus = "usb"
vid = 0x1532
pid = 0x0067

[roles]                            # how each node gets its role
main  = { interface = 0 }
panel = { interface = 1, node = "hidraw" }
side  = { interface = 2, variants = ["side12", "side7", "side2"] }

[variants]
side12 = { name = "12-button panel", default = true }
side7  = { name = "7-button panel" }
side2  = { name = "2-button panel", supported = false }

[dpi]
min = 100                          # to check in the M2 DPI spike
max = 16000
step = 50
```
- **Roles** are matched in this order: `interface = N` (the USB interface number), `capability = "joystick" | "mouse" | "keyboard" | "keys"` (for nodes with no interface, e.g. the xone pad: `pad = { capability = "joystick" }`), and `node = "hidraw"` for a vendor hidraw node. A node matching no role isn't part of the definition's inputs (it's passed through and never grabbed).
- **Inputs** list every input the GUI shows by name. A node may also send codes not listed (e.g. a keyboard's whole key set): they get the generic name from the code tables and stay mappable, reached with press to find (§7.1).
- **Variants:** a role with `variants` is never used bare; its inputs are written with the variant as the role (`side12/KEY_1`, `side7/KEY_1`, `SPEC.md` §6.5). `default = true` is the panel assumed with no saved selection; `supported = false` marks a variant shown as "not supported yet".
- **Controllers** add `virtual-pad = "xbox360"` (the identity file) and `xbox-type = true` when no "seen as an Xbox pad" warning is needed (`SPEC.md` §5.2 Controllers).
- **Renamed inputs:** if an input id ever has to change, the definition gains `[aliases] "old-id" = "new-id"` and a format migration applies it to stored mappings (`SPEC.md` §6.5: ids never change silently).

### Generic definitions (built from capabilities)
- `generic = true`, `name` from the evdev name of the device's first node, `kind` per `SPEC.md` §5.1 Profiles (a joystick node makes it a controller, else pointer axes a mouse, else a keyboard), `[[match]]` with its bus, vendor and product.
- Instead of `inputs`, one `[[nodes]]` entry per role with its codes: `{ role = "if0", codes = ["BTN_LEFT", "BTN_RIGHT", "REL_WHEEL+", "REL_WHEEL-"] }`. New codes are added when seen; none is removed (`SPEC.md` §6.5).
- **Roles of generic devices:**
  - a node with a USB interface: `if<N>` (`if2/KEY_1`), behind a Logitech receiver too (`/input1:2` gives `if1`);
  - any other node: by capability, in the device's node order: `pad` (joystick), `mouse` (pointer axes), `kbd` (letter keys), `keys` (other keys, e.g. consumer or power keys). A second node of the same capability gets `2`, then `3` (`kbd2`).

### What makes one device (grouping nodes)
Starting from each input node's sysfs path, walk up to the first ancestor that is one of:
1. a **HID device whose parent is also a HID device** (a device paired to a receiver, e.g. Logitech's);
2. a device on a **controller transport bus** under USB (the xone GIP bus);
3. the **USB device** (`devtype=usb_device`).

Nodes with the same such ancestor form one device. A node with none (Bluetooth, i8042, I2C, platform) is grouped with the other nodes of its parent device. A hidraw node joins the device of its HID device. The USB interface number is read from the `usb_interface` ancestor's `bInterfaceNumber`, which matches the `phys` suffix (`/inputN`) that `SPEC.md` §4.2 names. The device's VID:PID for its type is the input node's own (evdev) ids, not the USB device's: behind a receiver or the xone adapter they differ.

**Sibling nodes** on one interface (Naga interface 1) share the role. An input id names a role and a code, so a code that two siblings can send is one input, and a changed mapping grabs every node of the interface that can send it (`SPEC.md` §4.2).

### Virtual pad identity
`data/virtual-pads/xbox360.toml` (the default, `SPEC.md` §5.2 Controllers):
```toml
version = 1
name = "Microsoft X-Box 360 pad"   # xpad's name, unchanged, since games may match it
bus = "usb"
vid = 0x045e
pid = 0x028e
version-id = 0x0114
buttons = ["BTN_SOUTH", "BTN_EAST", "BTN_NORTH", "BTN_WEST", "BTN_TL", "BTN_TR",
           "BTN_SELECT", "BTN_START", "BTN_MODE", "BTN_THUMBL", "BTN_THUMBR"]
rumble-effects = 16

[axes]
ABS_X     = { min = -32768, max = 32767, fuzz = 16, flat = 128 }
ABS_Y     = { min = -32768, max = 32767, fuzz = 16, flat = 128 }
ABS_RX    = { min = -32768, max = 32767, fuzz = 16, flat = 128 }
ABS_RY    = { min = -32768, max = 32767, fuzz = 16, flat = 128 }
ABS_Z     = { min = 0, max = 255 }
ABS_RZ    = { min = 0, max = 255 }
ABS_HAT0X = { min = -1, max = 1 }
ABS_HAT0Y = { min = -1, max = 1 }

[labels]
BTN_SOUTH = "A"
BTN_EAST = "B"
BTN_NORTH = "X"   # xpad reports X as BTN_X, an alias of BTN_NORTH (0x133)
BTN_WEST = "Y"
BTN_TL = "LB"
BTN_TR = "RB"
BTN_SELECT = "View"
BTN_START = "Menu"
BTN_MODE = "Xbox"
BTN_THUMBL = "L3"
BTN_THUMBR = "R3"
```
Checked against the kernel's `xpad.c` (2026-11-28): the name (its device table entry for `045e:028e`, which sets no mapping flags, so the d-pad is the hat axes), the buttons, and X and Y reported as `BTN_X` and `BTN_Y`, which `input-event-codes.h` defines as `BTN_NORTH` and `BTN_WEST`. The stick (±32768, fuzz 16, flat 128) and trigger (0–255) parameters match too, but were read from a partial copy of the file, so M2 checks them again on a real pad. xpad sets no version (it comes from the pad's USB descriptor); `0x0114` is the value wired 360 pads commonly report, to check in M2. Rumble uses the kernel's memoryless force feedback, which holds 16 effects. One identity can list several nodes later (`SPEC.md` §5.3), so the file format leaves room for a `[[nodes]]` list; v1 reads only the single-node form.

### Virtual keyboards and mice (names and ids, left to item T by ADR 0005)
| Device | Name | Bus, vendor, product | `phys` |
|---|---|---|---|
| Per physical device | `<type name>[ <slot>] (Input Configurator)`, the slot number from slot 2 on | `BUS_VIRTUAL`, the real device's vendor and product | `input-configurator/dev/<type-id>/<slot>` |
| Controller companion | `<type name>[ <slot>] (Input Configurator)`, as above | the same rule | `input-configurator/companion/<type-id>/<slot>` |
| Virtual pad | the identity's name | the identity's ids | `input-configurator/pad/<n>` |
| Macro pointer | `Input Configurator macros` | `BUS_VIRTUAL`, `0000:0001` | `input-configurator/macros` |
| Absolute pointer | `Input Configurator absolute pointer` | `BUS_VIRTUAL`, `0000:0002` | `input-configurator/absolute` |

- The real vendor and product keep KDE's per-device section readable and let libinput's per-device quirks still apply; the name, which differs per slot, keeps KDE's settings apart (ADR 0005). A pad's companion uses the type name, while the pad itself uses xpad's name, so they never share a KDE entry.
- The service recognises its own devices by `/devices/virtual/` plus the `input-configurator/` `phys` prefix (ADR 0005), and test builds accept `ic-sim/` (ADR 0012).
- Virtual devices have an empty `uniq`.

### Drawings
- **SVG, restricted** to what our renderer draws: `path`, `rect`, `circle`, `ellipse`, `line`, `polygon`, `g`, with no transforms, gradients, text or CSS. Colours aren't in the file: elements carry classes (`body`, `well`, `input`, `outline`) and the GUI paints them from its palette, so light and dark work (ADR 0011).
- **Inputs** are elements with `data-input="<input id>"` (input ids contain `/`, which an XML `id` can't), plus `data-anchor="x y"`, `data-label="x y"` and `data-side="left|right|center"` for the leader line and callout, as in spike T0. Names and defaults come from the definition, not the SVG.
- **Variants:** inputs of a panel are grouped in `<g data-variant="side12">`; the GUI shows the group of the panel in use. **Views:** a drawing may hold several `<g data-view="<id>" data-name="Top">` groups, shown side by side or as tabs (decided in the mockup update, M4 step 0).
- **Inputs not in the drawing** are reached with press to find and the Changed buttons list (`SPEC.md` §7.1).
- **Rendering:** the `definitions` crate parses the SVG (`roxmltree`) into paths (`kurbo`) for hit-testing and drawing, as the spike did; the GUI draws them with Slint `Path` elements.
- **Placeholders:** until M6, the shipped drawings are the mockup's (redrawn as needed into this format). M6 replaces them; ids and the format stay.

## Rejected options

| Option | Why not |
|---|---|
| **Names and defaults inside the SVG** (spike T0) | The same input data would live in two files; the TOML also has to work for inputs with no drawing (generic devices, undrawn keys). The SVG keeps only geometry. |
| **Input ids as SVG `id`s** (spike T0) | XML ids can't contain `/`, and input ids do (`side12/KEY_1`). |
| **Grouping nodes by USB device only** | Puts every device paired to a Logitech receiver into one device, and every pad on one xone adapter into one device. |
| **Grouping by `phys` prefix** | `phys` formats differ per driver (`gip0.0` for xone) and SPEC §4.2 rules them out except for the interface suffix. |
| **Our own vendor and product ids for virtual keyboards and mice** | KDE's per-device settings section would then look the same for every remapped device except for its name, and libinput's quirks for the real device would no longer apply. |
| **Appending "(Input Configurator)" to the virtual pad's name** | Some games and libraries match pads by name; xpad's name is the safest. Our own pads are recognised by `phys`, not name. |
| **Full SVG support** (e.g. `resvg`) | A larger dependency for features the drawings don't need, and it would bring colours into the files, which must follow the palette. |

## Consequences

- Adding a supported device is one TOML file and one SVG, plus a device module only for vendor protocols.
- The examples for the three reference devices (`docs/examples/devices/`) move to `data/devices/` in M0, where tests parse them with the real code.
- **To check in M0:** the grouping rule and roles with `--list` on the reference machine (Naga interface 1's siblings, the G910's two interfaces, the Logitech receiver's paired devices) and with simulated devices in the test VMs.
- **To check in M1:** how KDE classifies a virtual device with `BUS_VIRTUAL` and the real vendor and product, and what its `kcminputrc` section looks like.
- **To check in M2:** the xone pad's evdev bus type (it decides its `[[match]]`), the Xbox 360 stick and trigger ranges and the version against a real pad, the Naga's DPI range and step.

## Amendments

### 2026-11-28
Found while implementing the grouping and `--list` (ROADMAP M0) on the reference machine:
- **The xone pad's evdev bus type is `BUS_VIRTUAL` (0x06)**, although its sysfs path is under the USB adapter, not `/devices/virtual/` (so the virtual-device rule, which goes by sysfs path, is unaffected). This settles the M2 check on its bus type. **`virtual` joins the bus names** (`usb`, `bluetooth`, `virtual`, `i8042`, `i2c`, `host`, else `bus<hex>`), in `[[match]]` tables and generic type ids; the Xbox One controller's `[[match]]` uses `bus = "virtual"`.
- **Bluetooth behind a USB adapter:** the walk up from a node stops below the first `bluetooth` subsystem ancestor (the HCI adapter and its connections). Otherwise every Bluetooth device on a USB Bluetooth adapter would reach the adapter's USB device, be grouped as one device and get the adapter's interface as its role. Bluetooth devices therefore fall to the "no such ancestor" case, as the decision intends: grouped by parent device, roles by capability, no port path.
- **Devices on a controller transport bus** (rule 2, xone's `xone-gip`) have **no USB interface**: the interface above them is the adapter's. They keep the adapter's USB port path, which orders pads on one adapter by `inputN` (`SPEC.md` §4.2 rule 4).

### 2026-11-29
- **Checked in M1** (test VMs, `spikes/README.md`): the virtual keyboards and mice with `BUS_VIRTUAL` and the real vendor and product are classified as keyboard and mouse by udev, and as keyboard and pointer by KWin. Their `kcminputrc` section is in the author's M1 checklist, since it appears only once pointer settings are changed in KDE.

### 2026-12-01
Checked in ROADMAP M2 step 1 (`spikes/README.md`), with the author's agreement:
- **The Naga Trinity's DPI range and step: 100–16,000 in steps of 50.** The mouse accepts any value from 100 to 30,000, written volatile only; 16,000 is its sensor's rated maximum.
- **The xone pad's X and Y** send `BTN_NORTH` and `BTN_WEST` (as xpad's `BTN_X` and `BTN_Y`), so its roles match the Xbox 360 identity's labels.
- **Over a USB cable, xone handles the pad too**, with the same ids, bus type, inputs and ranges: one type, with no second `[[match]]` needed. With `xpad` (a distro without xone) it isn't checked yet.
- **The Xbox 360 identity's stick and trigger ranges and version** stay as read from the xpad source; checking them on a real pad that reports this identity moves to the 8BitDo spike (ROADMAP After v1), since none is on hand.
- **A virtual pad's `<n>`** in `input-configurator/pad/<n>` (ROADMAP M2 step 5a, with the author): the order in which the service created it, from 1, counted while the service runs. It follows player order, since virtual pads are created in that order (`SPEC.md` §5.2 Controllers, Player order).
- **The pad over a USB cable with `xpad`** (checked in ROADMAP M2 step 6, `spikes/README.md`): bus `usb`, `045e:02ea`, the same inputs as over xone; the Xbox One controller's definition gets a second `[[match]]` for it.

### 2026-12-03
- **Inputs that need unlocking, and the quick-record suggestion, are data** (`SPEC.md` §5.1 Macros, §6.5), so the GUI's rules and texts about them name no device in code and a new definition (e.g. a G915 using the same module) gets them from its file. Added before the first release, so the format stays version 1:
  - per input, `needs-unlock = true`: it reports only while the definition's `module` has unlocked it (`SPEC.md` §5.2 Default action). Such an input with a non-empty `emits` (it sends a key of its own when locked, like G1–G9) can't be the quick-record shortcut; one with `emits = []` (M1–M3, MR) can, and the GUI says it works only while unlocked;
  - top level, `unlock-name`: what the GUI calls those inputs ("G-keys"). Required when any input has `needs-unlock`, and only then; those inputs require a `module`;
  - top level, `quick-record-suggestion = "<input id>"`: the button the quick-record setting suggests while it is empty and this type is known. It must be a listed input that can be the shortcut, on a keyboard or mouse.
  - `logitech-g910.toml` sets `needs-unlock` on G1–G9, M1–M3 and MR, `unlock-name = "G-keys"` and `quick-record-suggestion = "hidpp/MR"`; the `definitions` crate checks all three.

### 2026-12-03 (drawings)
Details the drawing format left open, settled while writing the placeholder drawings (ROADMAP M4) and checked by the `definitions` crate's `drawings` feature (only the GUI enables it, so the service links no SVG parser):
- **Views:** in a file with views, every top-level element is a `<g data-view="<id>" data-name="<shown name>">`; a file without one is a single view, `main`. The GUI shows one view at a time, chosen with a segmented control (mockup v4: the Naga's *Top* and *Side panel*). Variants (`<g data-variant>`) sit inside a view and can't nest.
- **Generic drawings** (`generic-keyboard.svg`, `generic-mouse.svg`, `generic-controller.svg`) name their inputs with `data-code="<standard code>"` (`BTN_LEFT`, `REL_WHEEL+`, `KEY_Q`) instead of `data-input`, because a generic type's input ids depend on its roles; the GUI draws a code on the device's input whose standard role is that code. A shipped drawing uses `data-input` only.
- **`data-anchor` is optional:** without it there is no leader line, and the callout's value is drawn inside the input at `data-label` (the Naga's side-panel tiles, the keyboard's keys). `data-side` defaults to `right`.
- **Refused:** elements other than `path`, `rect`, `circle`, `ellipse`, `line`, `polygon` and `g`; the `transform`, `style`, `fill` and `stroke` attributes; classes other than `body`, `well` and `outline`; a `viewBox` that doesn't start at `0 0`.
- **Checks:** every `data-input` is an input id of one of the definition's roles or variants (listed in `inputs` or not: the G910's main keys aren't), no input is drawn twice in one view and variant, and every listed input of a shipped type is drawn somewhere.
- A panel variant whose buttons aren't inputs (the Naga's 2-button panel) is drawn with decoration shapes only.


### 2026-12-04 (conversion)
From ROADMAP M4 step 2, *Convert to…* (`SPEC.md` §5.1), with the author's agreement:
- **Standard roles that are one input:** a d-pad reported as a hat axis (`ABS_HAT0X±`, `ABS_HAT0Y±`) and one reported as buttons (`BTN_DPAD_LEFT/RIGHT/UP/DOWN`) match, and so do triggers reported as axes (`ABS_Z`, `ABS_RZ`) and as buttons (`BTN_TL2`, `BTN_TR2`). The conversion knows these pairs; definitions don't repeat them.
- **Keys a shipped definition doesn't list** go to its first role (by USB interface) with no variants and no listed inputs, the role that sends a keyboard's whole key set (the G910's `keys`, the Naga's `extra`). A best guess: definitions say nothing about which role sends which key.
- **Built-in targets are kept:** a *this device's preset* action whose targets are only *No preset* or *No preset (except Global buttons)* carries over, since every type has those.

### 2026-12-04 (generic definitions)
From ROADMAP M4, generic definitions (`SPEC.md` §6.5 Device definition), refining the generic format and saying when type files change:
- **Inputs of a generic node:** every named key and button code (not `KEY_RESERVED`); `REL_WHEEL±` and `REL_HWHEEL±` when the node has the wheel or its hi-res axis; on a joystick node only, `ABS_HAT0Y±` and `ABS_HAT0X±` (the d-pad) and `ABS_Z`, `ABS_RZ` (the triggers), the absolute axes the engine takes as buttons. Sticks, pointer motion and the absolute axes of other nodes aren't inputs. Sibling nodes of one role share one list. A role with no input isn't written.
- **The kind** goes by udev's classes: a joystick node makes a controller, else a mouse node (pointer axes) a mouse, else a keyboard. A node with an empty evdev name gives the type the name `<bus> <vid>:<pid>`, since `name` can't be empty.
- **Written form:** `version`, `name`, `kind`, `generic = true`, then one `[[nodes]]` table per role (`role`, `codes`, a multi-line array), then `[[match]]`. The inline `nodes = [ { … } ]` form of the example above is read too; TOML 1.0 inline tables can't span lines, so long code lists don't fit it.
- **Lookup of a stored type:** by its file name, which is the generic type id, so by bus, vendor and product (and the evdev name for `0000:0000`). A type file named like a shipped type is ignored: shipped definitions come first.
- **Growing** keeps the stored file's text, comments included, and only adds the missing codes after the existing ones and the missing roles after the existing `[[nodes]]`; its name, kind and `[[match]]` stay.
- **Type files are derived, outside the undo history (ADR 0022).** The service writes one when its type has a preset, a slot setting or a profile entry (a preset or device-settings file counts even when broken), grows it when a device of the type connects with codes it lacks, and deletes it once none is left: after a change made in the app (a batch, an undo or redo, *Reset*, the Preset menu, *Forget this slot*) and at start, never after a hand edit, as `SPEC.md` §6.5 says. While a profile can't be read, no type file is deleted, since its entries aren't known. None of these writes is a history step, and a GUI batch that creates a type's first preset holds the preset only: a type file in a step would make the step's undo conflict, and so drop it, as soon as a device grew the file. So that an undo can bring a type back while no device of it is connected, the service keeps every generic definition it has seen during the session in memory and writes the file again from there. A type file deleted by hand is forgotten (`SPEC.md` §6.5: the item no longer exists) until a device of the type connects.
- **A broken type file** is never written or deleted automatically (`SPEC.md` §5.2). With no last good version, its type's devices stay native: checked when a device opens, so a file fixed by hand takes effect at the device's next connection or the next start. Its *Reset* rebuilds it from the connected devices of the type, plus the inputs its presets and Global buttons map that they lack, and is refused while none is connected.

### 2026-12-12 (generic kind)
From a test on Bazzite (`--list` of both devices), with the author's agreement: a Royal Kludge keyboard (Sinowealth chip, `258a:0150`, evdev name "SINOWEALTH Gaming KB") was listed as a mouse. Its interface 0 is a keyboard; interface 1 holds eight nodes, among them a keyboard, consumer and system keys, and a mouse. The same test's mouse dongle (Compx VXE, `3554:f58a`) has a keyboard on interface 0, keys on interface 1 and its mouse alone on interface 2. This refines the kind rule of the 2026-12-04 amendment and of `SPEC.md` §5.1 Profiles:
- **The kind:** a joystick node makes a controller, as before. Otherwise a mouse node that is the only node udev classes on its USB interface makes a mouse (a mouse's own interface). Otherwise the device's **first node** in its node order (the kernel's `inputN` order, so USB interface 0 first) that udev classes as a mouse or a keyboard decides, the mouse class first on a node with both; with neither, a keyboard. Without USB interfaces (Bluetooth), only the first-node part applies. Checked against both devices above and the reference machine's (`--list`): the Naga's layout, a Logitech receiver's mouse and keyboard, a KVM switch's two mice and a YubiKey keep their kinds.
- **Known miss:** a keyboard with a mouse interface of its own (trackball or pointing-stick keyboards) is a mouse: its layout is the mouse dongle's above.
- **A stored type file's kind follows its device:** the service always took a generic device's kind from its nodes, never from the file, so a file written under the older rule would show the GUI a kind the service doesn't use. When a device of the type connects with another kind, the file is grown with the new `kind`, its comment kept, like new inputs. This replaces "its name, kind and `[[match]]` stay" of the 2026-12-04 amendment's *Growing* point for the kind only.
- **Rejected:** the first node alone (without the lone-mouse step), which makes the mouse dongle above a keyboard; the lowest interface's USB boot protocol (`bInterfaceProtocol` 1 or 2), since Bluetooth devices have no interfaces and many gaming devices declare no boot interface; a per-type kind chosen by hand, which needs a GUI setting, a type file field and a mockup change (it can come later if a device needs it).
- **Nodes udev doesn't class** (only `ID_INPUT=1`, e.g. the keyboard's `ABS_MISC`-only and *System Multi Axis* nodes, the Naga's second interface-1 node) are never opened, since the access rule doesn't cover them (`SPEC.md` §6.3), and give a generic definition no inputs. Their roles stay as before.
