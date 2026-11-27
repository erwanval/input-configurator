# ADR 0010: The service links glibc and the system libudev; the helper is a static musl binary

- **Status:** Accepted (2026-11-27). Replaces the "fully static (musl) service" point of ADR 0002 (see its 2026-11-27 amendment); the rest of ADR 0002 stands. To verify in T0: the service built this way runs on the Nobara machine and the Bazzite VM.
- **Related:** `SPEC.md` §6.3 (Installation); `ROADMAP.md` T0, T2, T9, M5; ADRs 0001, 0002, 0008.

## Context

ADR 0002 made the service a fully static (musl) binary, so it would run on any distro. The service needs udev data: device discovery, hotplug, the `ID_INPUT_*` properties and the USB port path. Raw kernel uevents arrive before udev has applied its rules, so they race the access rules, the helper's hide rules and the properties.

- libudev isn't shipped as a static library, and systemd doesn't support musl, so the `udev` crate (which links the system `libudev.so.1`) can't go into a static musl binary.
- The pure-Rust udev libraries found in this review are immature: `udevrs` (a port of eudev, unfinished API) and `basic-udev` (a few hundred lines, partial).
- "Runs on any distro" is already limited by the GUI, which links glibc dynamically (Wayland, fonts, GPU). Every target (Fedora, Bazzite, SteamOS) is systemd-based and ships `libudev.so.1`, whose ABI has been stable for many years.
- The helper needs no udev library: it writes rule files in `/run/udev/rules.d/` and runs `udevadm`.

## Decision

- **The service** is linked dynamically against glibc and the system's `libudev.so.1` only. It is built on an old glibc baseline (a container or `cargo zigbuild`), the same as the GUI. Everything else it uses (D-Bus, sd-notify, evdev, hidraw) is pure Rust.
- **The controller helper** stays a fully static (musl) binary: it is root code, and a static binary doesn't depend on the distro's libraries.

## Rejected options

| Option | Why not |
|---|---|
| Static musl service with its own udev reader (the udev netlink group, plus `/run/udev/data` at start) | About 300 lines on udev's private message and database formats; unchanged for years, but undocumented and ours to maintain. |
| Static musl service reading raw kernel uevents | They arrive before udev's rules run, so they race the access rules, the hide rules and the `ID_INPUT_*` properties. |
| A pure-Rust udev crate | Too immature to put under the safety-critical service. |

## Consequences

- The release builds the service and the GUI on the same old glibc baseline; the helper is built for musl (ROADMAP T2, T9).
- A distro without systemd's `libudev.so.1` isn't supported; none of the targets is one.
- T0's hello-world service is built this way, so the build is checked on both test systems before M0.

## Amendments

### 2026-11-27
- **Checked in spike T0:** the service built on AlmaLinux 8 (glibc 2.28) ran on the reference machine and on the Bazzite VM. Besides glibc (`libc`, `libm`, `libdl`, `libpthread`) and `libudev.so.1`, it also links **`libgcc_s.so.1`**. Rust's standard library needs it on every glibc target, and every glibc distro ships it. The GUI built the same way links the same glibc libraries and `libgcc_s.so.1`, and loads Wayland, xkbcommon and fontconfig at run time.
