# input-configurator

Remap keyboard, mouse and game-controller buttons on Linux, with ease of use as the top priority: see your device, click the button, choose what it does.

**Status:** work in progress, no release yet. Remapping (keyboards, mice, controllers), macros and the GUI are done and used on the reference machine (ROADMAP M0 to M4). Next is M5: the download, first-run setup and in-app updates; until then the app can only be built from source. The roadmap is in `ROADMAP.md`.

MIT licence.

## Contributing

This is a personal project before anything else: issues and pull requests are welcome, and are handled on a best-effort basis, when time allows.

Start with `AGENTS.md`: it's the entry point for agents and humans alike, with the reading order, the safety rules for real input devices, and how work is recorded.

### Building

- **Rust** through rustup: `rust-toolchain.toml` pins the version (with the musl target for the helper). A distro's own `cargo` ignores that file, so put `~/.cargo/bin` first in `PATH`.
- **libudev headers** for the service: `systemd-devel` (Fedora) or `libudev-dev` (Debian, Ubuntu).
- **Checks:** `cargo xtask ci` runs what CI runs (format, clippy, test layers 1 and 3, the dependency rules, `cargo deny`; install `cargo-deny` with `cargo install cargo-deny --locked`). `cargo xtask help` lists the rest.
- `input-configurator-service --list` shows the devices as the service sees them. It only reads udev and sysfs.
