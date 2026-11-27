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
