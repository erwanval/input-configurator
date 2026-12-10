# Building and testing by hand

How to build the app from source, run it from the source tree, and run the tests. The rules for working on the project (safety with real input devices, privacy, git) are in `AGENTS.md`; the test layers and why they exist are in ADR 0012. Releases have their own page: `docs/releasing.md`.

## What you need

- **Rust through rustup.** `rust-toolchain.toml` pins the version, with the musl target for the helper; rustup installs it on the first `cargo` command. A distro's own `cargo` (Fedora's `/usr/bin/cargo`) ignores that file, so put `~/.cargo/bin` first in `PATH`.
- **Headers:** `sudo dnf install systemd-devel libxkbcommon-devel fontconfig-devel` (Fedora, Nobara). On Debian or Ubuntu: `libudev-dev libxkbcommon-dev libfontconfig-dev`.
- **For the checks:** `cargo install cargo-deny --locked`.
- **For release builds and the install tests:** `podman`. The first build makes the AlmaLinux 8 build image (`tools/release/Containerfile`), which takes a few minutes.
- **For the device and system tests:** libvirt with `virt-install`, and your user allowed to manage system VMs without a prompt (see "Test VMs" below).

## Build

Each binary builds in its own Cargo command, so features never merge between them (ADR 0013):

```sh
cargo build --release -p input-configurator-service
cargo build --release -p input-configurator
cargo build --release -p input-configurator-helper --target x86_64-unknown-linux-musl
```

This gives `target/release/input-configurator-service` (the remapping service), `target/release/input-configurator` (the GUI) and `target/x86_64-unknown-linux-musl/release/input-configurator-helper` (the root controller helper). These builds use your machine's glibc. The ones you give to other people come from `cargo xtask release` or `release-test`, which build on glibc 2.28 (ADR 0010).

`cargo xtask help` lists every project command.

## Run it from the source tree

A GUI started from `target/` is a **development build**. It works like an installed one, except that it never installs, updates or uninstalls itself.

> **Before you grab real devices:** the service grabs the keyboards, mice and controllers it remaps. If something goes wrong, hold **Ctrl+Alt+Backspace** for 2 seconds to give every device back. Never run simulated devices (`ic-sim`) on your own desktop: your session would receive their keys as real input. They belong in the test VMs.

1. **See what the service sees**, without changing anything: `target/release/input-configurator-service --list`. It only reads udev and sysfs.
2. **Device access.** The service needs the access that the app's udev rule gives: your keyboards, mice and controllers, and `/dev/uinput`. Installing a release once gives it. Without a release:

   ```sh
   sudo install -m 644 data/udev/70-input-configurator.rules /etc/udev/rules.d/
   echo uinput | sudo tee /etc/modules-load.d/input-configurator.conf
   sudo modprobe uinput
   sudo udevadm control --reload-rules
   sudo udevadm trigger --action=change --subsystem-match=input --subsystem-match=hidraw --subsystem-match=misc
   ```

3. **Start the service in a terminal.** First stop an installed one: `systemctl --user stop input-configurator`. Then run `target/release/input-configurator-service`. Ctrl+C stops it and gives every device back. `RUST_LOG=debug` gives more detail.
4. **Open the GUI** in another terminal: `target/release/input-configurator`. It connects to the running service. With no service running, it starts the installed user unit instead, which runs the installed version and not your build.
5. **Back to the installed app** afterwards: `systemctl --user start input-configurator`.

**Controllers** are hidden from games by the root helper. Without it, a remapped controller works, but games also see a silent "ghost" copy. To try a helper you built yourself, on your own machine:

```sh
sudo install -D -m 755 target/x86_64-unknown-linux-musl/release/input-configurator-helper \
  /usr/local/libexec/input-configurator/input-configurator-helper
sed 's|@HELPER@|/usr/local/libexec/input-configurator/input-configurator-helper|g' \
  data/systemd/input-configurator-helper.service | sudo tee /etc/systemd/system/input-configurator-helper.service >/dev/null
sudo install -m 644 data/systemd/input-configurator-helper.socket /etc/systemd/system/
command -v restorecon >/dev/null && sudo restorecon -R /usr/local/libexec/input-configurator /etc/systemd/system/input-configurator-helper.*
sudo systemctl daemon-reload
sudo systemctl enable --now input-configurator-helper.socket
```

`sudo /usr/local/libexec/input-configurator/input-configurator-helper uninstall` removes the helper and the udev rule again, as the app's uninstaller does.

## Tests

The tests are split into layers (ADR 0012).

| Command | Layer | What it runs | Where |
|---|---|---|---|
| `cargo xtask test 1` | 1 | The engine and the pure crates, no devices | Anywhere |
| `cargo xtask test 3` | 3 | The GUI, headless (Slint's testing backend), compared with the screenshots in `crates/gui/tests/snapshots/` | Anywhere |
| `cargo xtask check-deps` | | The dependency rules of ADR 0013 (no GUI crate in the service, a minimal helper) | Anywhere |
| `cargo xtask ci` | | What CI runs on every push: format, clippy, layers 1 and 3, the dependency rules, `cargo deny` | Anywhere |
| `cargo xtask test 2` | 2 | Simulated devices driving the real service (`crates/sim/scenarios/`) | Test VMs |
| `cargo xtask test 5` | 5 | System tests: the user unit, the helper, install, update and uninstall (`tools/test-vm/system-tests/`) | Test VMs |

- **A GUI screenshot changed on purpose:** look at the new image the failing test reports, then `IC_UPDATE_SNAPSHOTS=1 cargo xtask test 3` rewrites them all. Check the changed images in `git diff` before committing.
- **Run one test:** `cargo test -p <crate> <name>`. For the VM layers, `--only <prefix>` keeps the scenarios or scripts whose file name starts with it, e.g. `cargo xtask test 5 --only 00 --only 20` (`00-harness.sh` prepares the VM for the others).
- **The install tests** (`20-install.sh`) need three test releases, signed with a throwaway test key and kept only in the local release mock:

  ```sh
  cargo xtask release-test 0.1.0
  cargo xtask release-test 0.2.0
  cargo xtask release-test 0.3.0 --broken
  ```

  They cover a first run, an update, the automatic rollback of a release whose service dies, a tampered release, and the uninstall. `30-release.sh` tests a real release before it's published (`docs/releasing.md`), and skips when there's none.
- **Logs** of a VM run are in `target/test-vm/<vm>/layer<N>/`. A failed scenario's log ends with the service's journal.
- **One desktop's own parts** (KWin, Plasma's tray and notifications): `desktop = "KDE"` at the top of a scenario, or on one step, runs it only in a session of that desktop (`crates/sim/src/scenario.rs`). Elsewhere the scenario shows as skipped. A system test that has nothing to test exits with 77, also shown as skipped.

### Test VMs

Layers 2 and 5 run in libvirt VMs on your machine: Nobara KDE and Bazzite KDE on every run, Fedora KDE and Fedora GNOME at a milestone's end and before a release (`--vm fedora-kde`, `--all-vms`). A run reverts each VM to its `harness` snapshot, boots it, copies the builds in, runs the tests and shuts it down.

Setting them up once:

1. `tools/test-vm/setup-pool.sh <folder on a disk with ~250 GB free>` creates the storage pools.
2. `tools/test-vm/install-vm.sh nobara-kde` (then `bazzite-kde`, `fedora-kde`, `fedora-gnome`) downloads the installer and creates the VM. The installer itself needs your clicks: the script prints the steps.
3. In each VM: enable SSH (`sudo systemctl enable --now sshd`), then shut it down and take the `clean` snapshot. The first test run builds `harness` from it by itself.

`cargo xtask vm up <name>` boots a VM on `harness` and prints how to SSH into it; `vm down <name>` shuts it down. The how-to details (the VMs' quirks, driving their desktop, passing a real USB device) are in `.claude/skills/test-vm/SKILL.md`.

### What needs a person

The VMs can't check real hardware, games, or how things look and feel. Those checks are lists of exact steps in each roadmap item (`ROADMAP.md`, "Done when"), run on a real machine with the real devices.
