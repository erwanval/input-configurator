# ADR 0012: T10 — tests run without the author: simulated devices, a headless GUI and test VMs

- **Status:** Accepted (2026-11-28). To verify while building it (M0):
  - the tray and portal dialogs inside a virtual KWin;
  - which kernel driver binds to a simulated HID device;
  - libvirt snapshots of the test VMs.
- **Related:** `SPEC.md` §6.2, §6.3, §7.2; `ROADMAP.md` T10, M0 and every later item's checks; ADRs 0005 (own virtual devices), 0006 (custom engine), 0011 (Slint); `spikes/t0/README.md`.

## Context

In spike T0, most checks waited for the author: clicking through the GUI, double-clicking downloads, typing passwords at administrator prompts, starting tests in the VM. Implementation stalls while the agent waits. Test windows also kept opening over what the author was doing, because they ran on the author's desktop.

Some checks need a person, and always will: the real hardware (presses, DPI, G-key mode, the Xbox pad through `xone`), games, look and feel, and final acceptance. Everything else can run without the author if the project provides the tools.

Facts this relies on:
- Slint 1.19 has a headless backend. Its testing crate (`i-slint-backend-testing`) finds elements by accessible label or element id, clicks them and invokes their accessible actions. It also has an embedded MCP server that lets an agent inspect and drive a running app (`SLINT_MCP_PORT`, `slint/mcp` feature). The accessible labels required by ADR 0011 double as test handles.
- `kwin_wayland --virtual` renders to a virtual framebuffer, so its windows never reach the screen.
- A normal user can create uinput devices (`spikes/README.md`), and uinput can set a device's bus, vendor, product, version, name and `phys`. `/dev/uhid` (root only) creates HID devices that get a hidraw node, and kernel HID drivers may bind to them.
- A uinput or uhid device lives under `/devices/virtual/`, and the service ignores such devices so it never reads its own output (SPEC §5.2 Virtual devices, ADR 0005). Simulated devices are therefore invisible to it without a test mode.
- A simulated keyboard on the author's desktop would type into the author's apps: KWin reads every input device on the seat.
- The Bazzite VM from spike T0 works over SSH with a dedicated key, and the guest agent can set passwords and read files. Over SSH, `pkexec` finds no polkit agent.

## Decision

Tests are organised in layers. Each layer runs without the author except the last.

1. **Engine unit tests** (SPEC §6.2): the pure state machine, with events in, events out and timestamps. Run anywhere, including CI.
2. **Service tests with simulated devices**, run in the test VMs only (see Test VMs below):
   - **The service's test mode.** A test build of the service, with the Cargo feature `simulated-devices`, treats a node under `/devices/virtual/` as a physical device when its `phys` starts with `ic-sim/`. Every other virtual node stays ignored, including the service's own (ADR 0005), which use a different `phys` prefix.
     - Release builds never enable the feature. The T9 release job checks that, and the service reports its build features in `--version`.
     - The simulator sets `phys` to `ic-sim/<port path>/input<N>`, so the USB interface rule (`/inputN`) and the slot ordering by port path (SPEC §4.2) work unchanged.
   - **Simulated input devices** (`uinput`): keyboards, mice and pads built from **device descriptions recorded once** from the author's devices: ids, name, capabilities, the `phys` pattern, and the HID report descriptor where there is one. They replay scripted event sequences.
   - **Simulated HID devices** (`uhid`, root, VM only) for the vendor protocols on hidraw: Logitech HID++ (G910 G-key mode) and the Razer reports (Naga DPI). A small fake firmware answers the requests, as `spikes/README.md` documents them.
   - **What the service emits** is read back by the harness as root in the VM, since normal users can't read uinput keyboards and mice.
   - Limits:
     - the Xbox pad can only be simulated at the event level, not through its `xone` driver;
     - a simulated HID device may not get the same kernel driver as the real one.

     Both stay on the author's hardware checklist.
3. **GUI tests, headless:**
   - Slint's testing backend drives the GUI by accessible label against a test service (or a fake IPC peer). The agent reviews in-app snapshots, and can compare them with reference images.
   - The MCP server is for exploratory checks by an agent, enabled only with `--features slint/mcp` in test runs, never in releases.
   - Nothing appears on the author's screens.
4. **Desktop integration, in a virtual KWin:** the tray, portal dialogs and Wayland behaviour run in `kwin_wayland --virtual` with its own D-Bus session (`dbus-run-session`). If that turns out not to work for one of them, the test moves to the VM.
5. **System tests, in the test VMs** (see Test VMs below):
   - The VM is reverted to a clean libvirt snapshot before each run.
   - In the test VMs only, a polkit rule lets the test user run the app's `pkexec` actions without a password. The real `pkexec` path then runs unattended over SSH, unlike `sudo`.
   - The release mock (GitHub Releases API) runs inside the VM; the libvirt firewall zone blocks VM-to-host traffic, and the host firewall is not changed.
   - Scripts are driven over SSH with a dedicated key, and collect logs and results.
   - The VM is shut down after the run.
6. **Author checklists**, batched and kept short, for what only a person can do:
   - one recording session per device (descriptions and scripted presses for layer 2);
   - checks on real hardware, including the Xbox pad over `xone`;
   - games (Ember Knights);
   - look and feel;
   - acceptance of each roadmap item.

   The agent prepares the exact commands, and the steps that can run without the author run first.

- **Test VMs**, under libvirt on the reference machine, each at its own pace:

  | VM | Why | Runs |
  |---|---|---|
  | **Nobara KDE** | The author's distro, but a clean install: no access rules from other packages (OpenRGB, Steam), so it tests what the app installs itself | every run of layers 2 and 5 |
  | **Bazzite KDE** | Immutable system, SELinux enforcing, InputPlumber, `/usr/local` as a symlink | every run of layers 2 and 5 |
  | **Fedora KDE** | Fedora is a stated target (`SPEC.md` §2), close to Nobara | at the end of each milestone and before a release |
  | **Fedora GNOME** | GNOME isn't a priority, but is expected to work (`SPEC.md` §3): the tray through AppIndicator, launching a download | before a release |

  - Each VM keeps a clean snapshot taken right after its install, with SSH, the guest agent and the polkit rule set up.
  - The VMs' disks live in a storage pool on a data disk, not on the system disk. Each takes about 35 GB once installed, plus its snapshots.
  - Only the VMs a run needs are started, and they're shut down after it.
- **One entry point** runs the layers (e.g. `cargo xtask test <layer>`) and prints a summary. Layers 1 and 3 run in CI (T9); layers 2, 4 and 5 run locally.
- **Recorded fixtures are tracked only after review:**
  - device descriptions have serials (`uniq`) removed (ADR 0009);
  - event sequences are scripted button presses, never free typing;
  - the author reviews each fixture before it's committed. Raw recordings stay in the git-ignored `spikes/logs/` (AGENTS.md Privacy).
- **Safety:** simulated input devices and root steps never run on the author's desktop. Grab tests in the VM grab simulated nodes only.

## Rejected options

| Option | Why not |
|---|---|
| Tests on the author's desktop with the real devices | They need the author for every run, interrupt the author's work, and risk leaving the real keyboard grabbed. |
| Simulated devices on the author's desktop | KWin would receive their events as if typed on a real keyboard. A udev rule giving them another seat would need root on the author's machine. |
| A fake evdev layer inside the service instead of kernel devices | It skips the kernel paths (uinput, grabs, udev properties) where real bugs hide. The engine's pure tests already cover the logic without devices. |
| Xvfb or X11-only GUI testing | The target is Wayland, and Slint's headless backend needs no display at all. |
| openQA-style image-based VM testing | Heavy to set up and maintain for one author; SSH scripts and the Slint test API cover our cases. |
| All layers on GitHub Actions | The private repo's minutes and the lack of uhid and root on hosted runners make device and system tests impractical there. Those layers stay local. |
| Every VM on every run | Fedora KDE adds little over Nobara between milestones, and GNOME isn't a priority; running them every time would slow each run for little gain. |

## Consequences

- The service gains a compile-time test mode. It must stay out of release builds, and T9 checks that.
- Every GUI control's accessible label is also its test handle (ADR 0011), so renaming a label means updating the tests.
- M0 builds the harness before the features that rely on it: the simulator crate, the recorder, the VM runner with snapshots, the headless GUI helpers and the entry point.
- Each roadmap item's "Done when" is checked by the harness where possible; the author's checklist covers the rest.
- The Nobara, Fedora KDE and Fedora GNOME VMs must be installed (the author clicks through each installer once). The Bazzite VM from spike T0 moves to the data-disk pool.
- To verify while building it: the tray and portals inside a virtual KWin; which kernel driver binds to a simulated G910 or Naga (`hid-logitech-hidpp` or `hid-generic`), and what that changes; libvirt snapshots of the VMs (UEFI NVRAM included); that each VM's polkit rule covers exactly the app's actions.

## Amendments

### 2026-11-28
From building the simulator and the test VMs (ROADMAP M0, steps 3 and 4 setup):
- **Simulated nodes without a USB interface** (a pad behind the xone adapter) get the `phys` `ic-sim/<port path>/node<i>`; the service reads no interface from it, as for the real pad (ADR 0018, 2026-11-28 amendment).
- **`ic-sim` refuses to create devices outside a test VM:** `systemd-detect-virt --vm` must find a hypervisor and the firmware vendor must be QEMU. There is no override.
- **Device descriptions** live in `crates/sim/devices/<type-id>.toml`, recorded by `ic-sim record`, which reads sysfs and axis ranges only: no event, no serial. **Scenarios** (`crates/sim/scenarios/`) are written by hand as scripted steps; event sequences are recorded from the real devices only if a test needs real timings or `MSC_SCAN` values.
- **Other packages' access rules are in almost every VM:** KDE Connect's (`/dev/uinput`) on every KDE VM, Steam's and OpenRGB's on Nobara KDE too, and several more on Bazzite. Only Fedora GNOME has none. So the Nobara row's reason ("no access rules from other packages") doesn't hold. Instead, **tests of the app's own access rule hide those rules for the run**: empty files with the same names in `/etc/udev/rules.d/` (which override `/usr/lib/udev/rules.d/`), then a udev reload and trigger; the snapshot revert undoes it. The VMs otherwise stay as users have them.
- **Snapshots checked:** each VM has a `clean` snapshot (installed, updated, SSH, guest agent; no polkit rule yet). A snapshot of a VM that's shut off is an internal disk snapshot: the UEFI variables aren't included, which is harmless while boot entries don't change. Revert, boot and SSH work. The scripts are in `tools/test-vm/`.

### 2026-11-28, the VM runner
From building the runner (ROADMAP M0 step 4), with the author's choices:
- **Two snapshots per VM.** `clean` stays as installed (updated, SSH, guest agent), for a real first-run `pkexec` click and for access tests. `cargo xtask` builds **`harness`** from it (`tools/test-vm/snapshot/`): the polkit rule, the test user's **autologin** and the SSH key, and rebuilds it by itself when those files or the key change (a fingerprint in the snapshot's description). Runs revert to `harness`. This replaces "a clean snapshot … with the polkit rule set up" above.
- **Autologin** is needed: uaccess ACLs go to the user owning seat0's active session, and Bazzite (unlike Nobara) boots to the greeter. All three KDE VMs use Plasma Login Manager, Fedora GNOME uses GDM.
- **The polkit rule allows any `pkexec` for the test user** for now: the app's root-step programs don't exist until M5, which narrows it to them.
- **Layer 2** installs a test-only udev rule (`tools/test-vm/run/`) that gives the seat user's ACL to simulated nodes (`phys` `ic-sim/*`) and `/dev/uinput`, since the app's rule leaves virtual devices out, and loads `uinput` (not loaded at boot on Nobara). It plays every scenario in `crates/sim/scenarios/`. A scenario's `exec` step checks its output with `expect` (substrings, in order) and `expect-absent`; a failed step fails the scenario.
- **Layer 5** runs the scripts in `tools/test-vm/system-tests/`. In M0 that's the harness's own check: `pkexec` runs unattended over SSH, the test user owns seat0, and hiding other packages' access rules works (`/dev/uinput`'s ACL, recomputed with `setfacl -b` and a change event, comes from other packages' rules before, KDE Connect's on every KDE VM, and from nothing after; Fedora GNOME has no such rule). A file is hidden when systemd doesn't ship it and it sets access (`uaccess`, `MODE`, `GROUP`, `OWNER`, `setfacl`); only input, hidraw and misc devices are re-triggered.
- **VMs run one after the other**: two at 8 GiB each don't fit in the reference machine's free memory alongside the desktop.
- **The SSH key** lives in `$XDG_STATE_HOME/input-configurator/test-vms/` (default `~/.local/state/…`), with its known-hosts file (host keys stored under the VM's name) and an ssh config for reaching the VMs by name. Never in the repository or a scratchpad. A missing key is regenerated and installed with the test password.

### 2026-11-28, the service under test
From the safety foundations (ROADMAP M0, step 5):
- **The service runs under its real user unit** in layer 2: the runner installs `data/systemd/input-configurator.service` pointing at the test build (features `simulated-devices` and `test-hooks`). Scenarios start, kill and restart it with `systemctl --user`, and read its journal; helper scripts in `tools/test-vm/run/` reset it between scenarios.
- **Scenario `exec` steps** also take `exit-code` (the status the command must end with) and `within-ms` (retry every 200 ms until every expectation holds), for state that settles asynchronously.
- **`ic-sim watch <phys prefix>`** prints the key events of simulated nodes or of the service's own virtual devices, so a test checks what the service emits and that a grabbed node gives other readers nothing. It refuses any other prefix and runs only in a test VM. For it, the layer 2 udev rule also gives the test user the ACL of the service's own devices (`phys` `input-configurator/*`); the service itself still never opens them.

### 2026-11-29, configurations and measurements
From ROADMAP M1 step 3:
- **Configuration fixtures** live in `crates/sim/fixtures/` (one folder per configuration) and are staged as `fixtures/`; `run/use-config.sh <name>` installs one as `~/.config/input-configurator/`, or none (a first run). The runner now copies staged folders recursively.
- **Scenario helpers:** `run/led.sh <phys> <led>` prints a LED's brightness from sysfs; `run/classify.sh <phys>` prints a device's udev `ID_INPUT*` properties and KWin's view of it over D-Bus; `run/kwin-devices.sh <s>` prints KWin's device signals with their time.
- **`ic-sim settle`** times how long KWin takes to add a new virtual device, and how long after udev finished with it.
- **`cargo xtask test 2|5 --only <name>`** runs only the scenarios or scripts whose file name starts with `<name>`, for iterating on one.

### 2026-12-01, vendor protocols and force feedback
From ROADMAP M2 step 2, with the author's agreement (`spikes/README.md`, Simulated HID devices):
- **Simulated HID devices are uhid devices on the virtual bus (`0x06`)**, so only `hid-generic` binds to them: on the real bus and ids, Bazzite's OpenRazer driver would claim a simulated Naga and expect a USB device behind it. This settles the open point on which kernel driver binds.
- **Only the vendor part of a real descriptor is simulated.** A description's `[[hidraw]]` entry gets a hand-written `simulate` descriptor holding only vendor-page application collections, so the kernel makes no evdev node from it (the `[[nodes]]` are the evdev side); reports keep the real device's bytes. A hand-written top-level `firmware` names the fake firmware in `ic-sim` that answers it: the G910's HID++ (feature lookup, G-key unlock and lock, G1–G9 as F-keys or HID++ reports, a request left unanswered on demand) and the Naga's Razer reports (DPI current and stored, panel swaps, no more answers after another transaction id), as `spikes/README.md` records the real devices.
- **Force feedback on simulated pads:** each upload and erase is accepted at once and every request logged. The helpers that accept them are in `ic-uinput`, shared with the service's virtual pads.
- **Scenario steps:** a target `<device>/hid/<input>` presses, releases or sets a vendor input through the firmware (`G1`, `panel`…); `state = "<device>"` prints the firmware's state and the force-feedback log, checked with `expect` and `within-ms` like a command. `ic-sim hid` (write, read, feature) and `ic-sim rumble` talk to simulated devices only, as the service will.
- **Layer 2** loads `uhid` and gives the test user `/dev/uhid` and every hidraw node made through uhid (matched by device path). A unit test parses every tracked description.

### 2026-12-02, the controller helper
From ROADMAP M2 step 6 (ADR 0021):
- **Layer 2 installs the helper's test build** (feature `simulated-devices`, static like a release build) in `/usr/local/libexec/input-configurator/`, with its socket and service units from `data/systemd/` in `/etc/systemd/system/`, and enables the socket, as the root step of first run will. Scenarios with simulated pads therefore run with their pads hidden, as on a desktop with the helper installed.
- **Scenario helpers:** `run/access.sh <phys prefix>` prints each event and `js` node's mode, owner and whether the test user can open it; `run/away.sh <seconds> <phys prefix>` switches to a text console for that long and prints `access.sh` just before coming back; `run/helper-client.py` sends raw requests to the helper's socket (ones the service never sends, too) or holds a hide open; `run/helper-journal.sh` prints the helper's journal since the scenario's reset.


### 2026-12-08, the tray
From ROADMAP M4 step 6: **the tray is tested in the test VMs' own Plasma session** (layer 2), not in a virtual KWin: the desktop's tray is plasmashell, which a virtual KWin doesn't run. `run/tray.py` acts as the desktop's tray over the session bus (StatusNotifierItem and `com.canonical.dbusmenu`): it reads the tooltip, the icon's badge and the menu, and clicks items. `run/vm-access.sh grant | revoke` gives the test user the VM's own input nodes, which the service otherwise reports "no access" (the tray's error state). The VM staging holds the GUI next to the services, where the tray's *Open* looks for it.

### 2026-12-10, install and update flows
From ROADMAP M5: **the shipped GUI has command-line flows** so layer 5 can drive first run, updates and the uninstall over SSH without clicking: `input-configurator --install` (from a downloaded copy), `--update` (an installed copy checks its release URL; a downloaded copy updates to itself), `--fix-access` and `--uninstall` (options `--keep-system-parts`, `--delete-configuration`). They call the same `ic-install` functions as the dialogs and print each step. Exit status: 0 done, 1 failed or refused (for an update: nothing changed), 3 update rolled back. They are a user-visible interface (a friend can use them over SSH too), not a test feature, so they ship. `system-tests/20-install.sh` uses them with test releases from `cargo xtask release-test`, served by the release mock inside the VM.
