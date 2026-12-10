# ADR 0013: T2 — one Cargo workspace, with the pure engine and the data model apart from all I/O

- **Status:** Accepted (2026-11-28).
- **Related:** `SPEC.md` §6.1, §6.2, §6.3, §6.5; `ROADMAP.md` T2, M0; ADRs 0006 (custom engine), 0010 (service links glibc and libudev), 0011 (Slint), 0012 (test harness); spike T0 (`spikes/t0/`).

## Context

The app ships three binaries (`SPEC.md` §6.3): the GUI, the service and the controller helper. They have very different constraints:
- **The service** must not depend on GUI libraries. It links only glibc, `libgcc_s.so.1` and the system `libudev.so.1`, and is built on an old glibc baseline (ADR 0010).
- **The helper** is root code and a fully static musl binary (ADR 0010). It must stay small enough to review in full (ADR 0001).
- **The GUI** uses Slint (ADR 0011) and the install/update code.
- **The engine core** must be a pure state machine, tested without devices (`SPEC.md` §6.2, ADR 0004).
- The test harness needs a test build of the service, a device simulator and one entry point (ADR 0012).

Spike T0 used one workspace for the service, helper and install library, and separate workspaces for each GUI. It built the service and the GUI in an AlmaLinux 8 container (glibc 2.28) and the helper with the musl target. Building them together worked, but Cargo merges the features of every package built in one command, so a test feature or a GUI dependency could leak into the service if they were built together.

## Decision

**One Cargo workspace** at the repository root, edition 2024, resolver 3, with a pinned toolchain (`rust-toolchain.toml`). Crates live in `crates/`, shipped data in `data/`.

| Crate (folder) | Kind | Holds | May depend on |
|---|---|---|---|
| `codes` | lib | evdev code names and numbers (`KEY_Q` ↔ 16), generated once from the kernel's `input-event-codes.h`, plus the input-id syntax (`side12/KEY_1`, `main/REL_WHEEL+`) | nothing |
| `model` | lib | The configuration types (presets, profiles, macros, device settings, settings, state, `.icx`), their TOML schema, validation, name rules and migrations (ADR 0015) | `codes`, `serde`, `toml_edit` |
| `definitions` | lib | Device definitions and drawings (ADR 0018): parsing, the generic definition built from capabilities, and the shipped files embedded with `include_str!` | `codes`, `model` |
| `core` | lib | **The engine:** a pure state machine. Events and time in, outputs and commands out. No threads, no clock, no files, no devices | `codes`, `model`, `definitions` |
| `ipc` | lib | GUI ↔ service messages and framing (ADR 0014) | `codes`, `model`, `definitions` |
| `helper-proto` | lib | Service ↔ helper messages and the helper's fixed hello. No dependencies, so the helper stays small | nothing |
| `service` | bin `input-configurator-service` | Devices (evdev, uinput, hidraw, udev), the device modules (HID++, Razer), threads and timers (ADR 0016), config storage, the tray, D-Bus, the KWin script (ADR 0017), the helper client | the libs above, `udev`, `evdev`, `zbus`, `ksni` |
| `helper` | bin `input-configurator-helper` | The root helper (ADR 0001), built for `x86_64-unknown-linux-musl` | `helper-proto`, `rustix` only |
| `install` | lib | First run, update, rollback, uninstall (`SPEC.md` §6.3) | `model` (backups), HTTP and minisign crates |
| `gui` | bin `input-configurator` | The Slint GUI | `ipc`, `model`, `definitions`, `install`, `slint` |
| `sim` | lib + bin | The test harness's device simulator and recorder (ADR 0012) | `codes`, `definitions`, `evdev` |
| `xtask` | bin | The one entry point: `cargo xtask test <layer>`, `cargo xtask release` (ADR 0020) | anything; never shipped |

- **Device modules stay inside the service** (`service/src/devices/`), not in a crate of their own: only the service talks to devices. The ROADMAP's suggested `devices` crate is split instead into `definitions` (data, shared with the GUI) and these modules (I/O, service only).
- **Dependency rules**, checked in CI (ADR 0020):
  - `core`, `model`, `definitions`, `codes` and `ipc` do no I/O: no threads, files, sockets or clock. `core` gets the time as an argument.
  - The service's dependency tree contains no GUI crate (`slint`, `winit`, `wayland-*`, `fontique`, …).
  - The helper's tree contains only `helper-proto`, `rustix` and their own dependencies.
- **Each binary is built in its own Cargo command** (`-p <crate>`), so features never merge across binaries. The service and the GUI are built in the old-glibc container; the helper with the musl target.
- **Test features** stay opt-in and named once: `service/simulated-devices` (ADR 0012), `gui/mcp` (forwards `slint/mcp`) and `trace-input` (ADR 0019). Release builds never enable them (ADR 0020).
- **Shipped data** lives in `data/`: `data/devices/<type-id>.toml` and `.svg` (ADR 0018), `data/virtual-pads/`, the udev rule, the icon, the systemd unit templates. Crates embed what they need at build time, so each binary stays one file.
- **Release profile:** `opt-level = "s"`, `lto = true`, `codegen-units = 1`, `strip = true`, `panic = "abort"` (as in spike T0). `panic = "abort"` matters for the service: a panic in any thread ends the process at once, so the kernel releases every grab, instead of leaving the readers holding grabs with no engine until the watchdog fires (ADR 0016).

## Rejected options

| Option | Why not |
|---|---|
| The ROADMAP's five crates as they stand (`core`, `service`, `devices`, `ipc`, `gui`) | The GUI needs the device definitions and drawings but must not pull in device I/O, and `model` is needed by the service, the GUI, `ipc` and `install` alike. Splitting data from I/O keeps the engine and the schema testable on their own. |
| Separate workspaces per binary (as spike T0 did for the GUIs) | Shared crates would be path dependencies across workspaces, with one lock file each and versions that drift. One workspace with one Cargo command per binary gives the same isolation. |
| Device modules in their own crate | Only the service uses them, and they need its threads, hidraw files and timers. A crate boundary would add an interface with one user. |
| The helper sharing crates with the service beyond `helper-proto` | Every shared crate adds root code to review and could pull in libraries the static build doesn't want. |
| `panic = "unwind"` in the service | A panicking engine thread would leave the reader thread alive and holding grabs, with nothing to process input, until the watchdog fires 5 s later. |

## Consequences

- M0 creates this layout first. The spike's code (`spikes/t0/`) is a reference, not the start of these crates.
- New code must go where the dependency rules allow. The CI checks fail the build otherwise.
- `cargo test --workspace` runs the pure tests of every crate without devices (ADR 0012, layer 1). The service's device tests need the test VMs.
- `codes` is generated from kernel headers once and committed, so the build needs no kernel headers. A newer kernel's codes come with a regeneration and a commit.

## Amendments

### 2026-11-28
- **A thirteenth crate, `uinput`** (lib, package `ic-uinput`): creates uinput devices with any capability set, LEDs included, writes events to them and reads back what the desktop sends (LED changes). Used by the service (its virtual devices) and `sim` (simulated devices). It does I/O, so it isn't one of the pure crates; it depends on `libc` only.
  - Why: the `evdev` crate's uinput builder (0.13.2) can't declare LEDs, which the service's virtual keyboards need (`SPEC.md` §5.2 Virtual devices, LED forwarding) and simulated keyboards need to receive them.
  - Rejected: adding LEDs to `evdev` upstream (a git dependency until it's released, which `cargo deny` refuses), and a copy of the ioctl code in the service and in `sim`.
  - The service still uses `evdev` for reading nodes, and `sim` for reading axis ranges.
- **Package names** are `ic-<folder>` (`ic-core`, `ic-codes`…), since a package named `core` would clash with Rust's own `core`; the binaries keep their names.
- **The sysfs capability bitmap parser** (`Bits`) lives in `codes`: it's pure, and both the service and the recorder read those bitmaps.

### 2026-12-10
- **The helper may also depend on `minisign-verify`** (MIT, no dependencies of its own), for its install mode's signature check (`SPEC.md` §6.3 Controller helper). `cargo xtask check-deps` allows it in the helper's tree.
  - Why: the install mode runs as root and must check the new helper's and udev rule's minisign signatures; a small crate with its own ed25519 and BLAKE2b can be read in full, unlike a general crypto stack, and writing our own ed25519 would be worse.
  - Rejected: copying its source into the helper crate (the same code, maintained by us).
- **`release`** (`ic-release`, bin, never shipped): signs and packs a release for `cargo xtask release` (ADR 0020), so xtask keeps to the standard library. May depend on anything, like xtask.
- **`install`** may also depend on archive and checksum crates (`flate2`, `tar`, `sha2`, `toml_edit` for the manifest), besides HTTP and minisign; it doesn't need `model` (the release tool writes the format version into the manifest).
- **The helper and `helper-proto` have their own fixed version** (`1.0.0`), not the workspace's: the helper's binary then changes only when its code does, so an update asks for root only then (`SPEC.md` §6.3 Helper version).
