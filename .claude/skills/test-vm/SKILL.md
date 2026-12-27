---
name: test-vm
description: Use when creating, starting, reaching or running tests in the input-configurator test VMs (libvirt: Nobara, Bazzite, Fedora KDE and GNOME), including install, update and root-step tests and simulated devices.
category: testing
---

# Driving the test VMs (input-configurator)

The rules are in `AGENTS.md` (Reference test machine, Safety, Working with the author) and ADR 0012, which lists the VMs and when each runs. This skill holds only how-to lessons. They come from spike T0 (Bazzite only), the M0 setup of all four VMs, the VM runner (M0 step 4) and the M1 scenarios: lessons marked *Bazzite* or *Nobara* may differ on the others.

## Run tests: `cargo xtask`
- `cargo xtask test 2` (simulated devices) or `test 5` (system tests): Nobara KDE and Bazzite KDE by default, one after the other (two 8 GiB VMs don't fit in the host's free memory). `--vm <name>` (repeatable, `ic-` optional), `--all-vms`, `--only <test>` (repeatable: only the scenarios or scripts whose file name starts with it, to iterate on one), `--keep-running`. Logs in `target/test-vm/<vm>/layer<N>/`; the run's exit status says whether everything passed.
- Each VM: revert to `harness`, boot, wait for SSH and the autologin session, copy `target/test-vm/stage/` (builds, `crates/sim/devices/`, `scenarios/` and `fixtures/`, `tools/test-vm/run/` and `system-tests/`) to `~/ic-test`, run, shut down.
- Layer 2 plays every `crates/sim/scenarios/*.toml`; layer 5 runs every `tools/test-vm/system-tests/*.sh` as the test user. A new test is a new file there.
- `cargo xtask vm up <name>` reverts to `harness`, boots and prints the ssh command; `vm down <name>` shuts it down; `vm prepare <name>` only builds the snapshot.
- A run shuts down a VM that was already running. An interrupted run leaves its VM up: `vm down`.
- **Another agent editing the same working tree:** run from a separate worktree holding only your changes, so its unfinished edits don't get into the build: `git worktree add --detach target/<name> HEAD`, then `git diff -- <your files> | git -C target/<name> apply`, run `cargo xtask test …` from there (a first build there starts from scratch), and `git worktree remove --force target/<name>` afterwards.

## Write a layer 2 scenario that drives the service
- The runner installs the service's real user unit (`data/systemd/`, `@EXEC@` → `~/ic-test/bin/input-configurator-service-sim`, the test build with `simulated-devices` and `test-hooks`). Drive it with `systemctl --user start | restart | stop | kill -s KILL input-configurator`.
- Start and end every scenario with `exec = ["sh", "../run/reset-service.sh"]`: it stops the unit and any service a scenario started outside it, clears the test hook variables, and removes the configuration, state and runtime folders, so scenarios don't affect each other. Scenarios run in alphabetical order: anything left behind leaks into the next ones. It also records the time for `../run/journal.sh`, which prints the service's journal (with systemd's own lines, e.g. `status=3`, `Watchdog timeout`) since that reset.
- A configuration: `exec = ["sh", "../run/use-config.sh", "<fixture>"]` copies `crates/sim/fixtures/<fixture>/` to `~/.config/input-configurator/` (`none`: a first run).
- **A failed scenario's log ends with the service's journal** since the last reset: read it before re-running.
- **A check of one desktop's own parts** (KWin, Plasma's tray, Plasma's notification rules) gets `desktop = "KDE"`, on the scenario or on that step; elsewhere it's skipped (exit status 77, "skipped" in the summary). Fedora GNOME found five scenarios without it on their first run there. Where GNOME behaves differently on purpose, add a `desktop = "GNOME"` step checking that (e.g. a recorded click has no `position`).
- **Stopping a process by name:** `pkill -x` and `pgrep -x` match the process name, which the kernel cuts to 15 characters (`input-configura`), so they find nothing, silently. Match the whole command line instead, anchored so the shell running `pkill` doesn't match itself: `pkill -f '^(.*/)?input-configurator-service-sim$'`. An unanchored pattern inside `exec = ["sh", "-c", "…"]` also matches that `sh -c` line and kills the step itself ("ended with signal: 15"); anchor on the start of the target's command line and bracket the dots: `pkill -f '^python3 -I [.][.]/run/helper-client[.]py hold'`.
- State that settles asynchronously (status after a restart, a journal line): `within-ms = <n>` retries the `exec` every 200 ms. A command expected to fail: `exit-code = 1`.
- Test hooks go into the unit's environment: `systemctl --user set-environment IC_TEST_STUCK_ENGINE=1` (or `IC_TEST_STUCK_READER=1`); `reset-service.sh` unsets them. Each fires once per runtime folder.
- A command that must keep running while the scenario goes on: `exec = ["sh", "-c", "<cmd> > ../x.log 2>&1 < /dev/null &"]`, then check `../x.log` with `within-ms`.
- What the service emits: `ic-sim watch input-configurator/ --for-ms <n>` (its virtual devices: keys, buttons, motion, wheel and absolute axes; `--times on` adds kernel timestamps), in the background like above; `ic-sim watch ic-sim/<port>/input<N>` on a grabbed node shows that other readers get nothing. The GUI's streams: `ic-sim gui-stream --for-ms <n>`. A LED: `../run/led.sh <phys> capslock`; how udev and KWin classify a device: `../run/classify.sh <phys>`.
- Timing: `python3 -I ../run/timeline.py <log> "KEY_E 1@0,KEY_E 0@32" [--tolerance <ms>] [--first]` checks events of a `--times on` log, in order, at those times from the first one (default ±8 ms; `--first` compares only the first ones, for a loop whose end depends on when the harness released the key).
- Any request only the GUI may send (`forget-slot`, `release-controller`, `undo`, `all-devices`…): `ic-sim gui-request '<json>'…` sends each in turn as the GUI and prints each answer as one JSON line (errors as `error: {…}`); the JSON is the IPC's own, e.g. `'"status"'` or `'{"forget-slot":{"slot":"xbox-one-controller/1"}}'`. `expect` strings must appear in output order: in a status, `devices` comes before `kept-pads`. Which virtual pads exist: `sh ../run/pads.sh`.
- The GUI recorder: `ic-sim gui-record --for-ms <n> [--focus <from>-<to>] [--close yes]` starts it as the GUI, optionally with the window focused between those times, then stops it (or disconnects) and prints the macro. Quick record and the cursor: `input-configurator-service-sim record | cursor`.
- The tray (ADR 0012 amendment of 2026-12-08): `python3 -I ../run/tray.py find | tooltip | badge | menu | click '<label>'` reads and clicks the service's icon over the session bus, as Plasma does (`busctl --user` finds the session bus over SSH). The VM's own keyboard, mouse and tablet are "no access" without the app's udev rule, which puts the tray in its error state: `sh ../run/vm-access.sh grant`, then restart the service; `revoke` before the scenario ends.
- Display scale: `sh ../run/scale.sh 1.5` (`kscreen-doctor`). Over SSH neither `WAYLAND_DISPLAY` nor the bus is set, and the session's socket is `wayland-1` on Nobara, `wayland-0` elsewhere: find the socket in `$XDG_RUNTIME_DIR`, never assume it. With the wrong one `kscreen-doctor` aborts with a core dump. KWin keeps the cursor on the same physical spot when the scale changes, so its logical position changes.
- **After writing a configuration file by hand**, wait for `<file>: reloaded` in `../run/journal.sh` (`within-ms`) before pressing anything: the service reloads 200 ms after the last change, and a key pressed earlier meets the old configuration.
- **The simulated devices follow `spikes/README.md`, not the code's assumptions.** The simulated G910 once reported MR in hardware mode, which the real one doesn't: the VMs passed while the real keyboard did nothing. When a hardware fact is corrected, fix `crates/sim/` in the same change.
- **The controller helper is installed in layer 2** (its test build, socket enabled, ADR 0021): a simulated pad that drives a virtual pad is hidden (its event and `js` nodes mode 0, `root:root`), so nothing can open it by path, the service included; it only has the file the helper handed over. `../run/access.sh <phys prefix>` prints each node's mode, owner and whether the test user can open it; `../run/helper-journal.sh` prints the helper's journal since the reset (the test user can read the system journal).
- Raw requests to the helper, without the service: `python3 -I ../run/helper-client.py send '<request>'…` prints each answer, `hold '<request>' <secs>` keeps the connection (and its hides) open; `@<phys prefix>` in a request stands for that input device's sysfs path. Killing the helper: `pkexec systemctl kill -s KILL input-configurator-helper.service`.
- A session switch: `../run/away.sh <secs> <phys prefix>` goes to VT 6 for that long, prints `access.sh` just before switching back. To check the helper alone, use `helper-client.py hold` rather than freezing the service (`kill -s STOP`): the unit's `WatchdogSec=5s` counts a service frozen longer as hung.
- A scenario waits for what it depends on: after `resume` or a hotplug, check `status` says `Remapped` (`within-ms`) before pressing a remapped key; a new virtual device settles first (about 450 ms on Bazzite).

## The VMs
- `ic-nobara-kde`, `ic-bazzite-kde`, `ic-fedora-kde`, `ic-fedora-gnome`. Each user name is the distro's name (`nobara`, `bazzite`, `fedora`), and its password is the same as the user name.
- Snapshots:
  - `clean`: installed, updated, SSH and the guest agent on. Nothing else, ever: it's the base for a real first-run `pkexec` click and for access tests.
  - `harness`, a child of `clean` built by `cargo xtask` from `tools/test-vm/snapshot/` (`provision.sh`, run with `sudo -S`): the polkit rule (any `pkexec` for the test user), autologin of the test user, the SSH key. Rebuilt by itself when those files or the key change: its description holds a fingerprint of them.
- libvirt system connection: `virsh -c qemu:///system …`. The runner expects the user to manage domains and pools without a prompt.

## Create or recover it
- **Scripts** in `tools/test-vm/`:
  - `setup-pool.sh <folder on a data disk>`, once: pools `ic-test-vms` (VM disks) and `ic-test-vms-iso` (its `iso/` folder, for installer ISOs). `virsh pool-dumpxml ic-test-vms` gives the folder.
  - `install-vm.sh <nobara-kde | bazzite-kde | fedora-kde | fedora-gnome>`: downloads and checks the ISO, creates `ic-<name>` (64 GB disk, UEFI without Secure Boot, the guest agent channel) and boots the installer without opening a window. It prints the steps left to do by hand.
- **virt-install defines a pool by itself** for the folder of any `--cdrom` file that isn't in a pool, even with `--dry-run`. Keep ISOs in `ic-test-vms-iso`, and never dry-run with an ISO from the scratchpad.
- **Create without Secure Boot** (*Bazzite*; Fedora and Nobara kernels are signed with keys the default firmware trusts, to check). The Bazzite kernel is signed with Universal Blue's key. With Secure Boot on, the installed system stops at a `grub>` prompt ("bad shim signature") until that key is enrolled (MOK) on first boot. In `virt-install`: `--boot uefi,firmware.feature0.name=secure-boot,firmware.feature0.enabled=no,firmware.feature1.name=enrolled-keys,firmware.feature1.enabled=no`; libvirt then picks the 4M qcow2 firmware without Secure Boot. For an existing VM, switch the loader to `OVMF_CODE_4M.qcow2` with `virt-xml --edit --boot …`, then `virsh start --reset-nvram`.
- The installer itself needs a person's clicks.
- **See the VM's screen without the host's desktop:** `virsh screenshot <vm> <file>`, then read it. It shows only the VM. Its libvirt now writes PNG whatever the file name says (check with `file`).
- **Click in the VM's desktop** (e.g. open the tray menu for a screenshot): QMP's `input-send-event` through `virsh qemu-monitor-command <vm> '<json>'`, an `abs` event per axis with the position scaled to 0–32767 (`x * 32767 / width`), then `btn` events (`"down": true`, then `false`). The monitor's `mouse_move <x> <y>` (`--hmp`) didn't land there: the first try opened Plasma's "Peek at Desktop" in the corner.
- **Type on the VM console** (e.g. GRUB): `virsh send-key <vm> KEY_…`, one call per key, with US key names (`KEY_LEFTSHIFT KEY_9` for `(`). Useful for `ls (hd0,gpt2)/` or `configfile` at a `grub>` prompt.
- **The guest agent** is in Bazzite. *Nobara* doesn't ship it: `sudo dnf install -y qemu-guest-agent && sudo systemctl enable --now qemu-guest-agent` (its warning about a non-existent `dev-virtio…device` unit is harmless). An older VM without the channel gets it live: `virsh attach-device <vm> <xml> --live --config` with `<channel type='unix'><target type='virtio' name='org.qemu.guest_agent.0'/></channel>`. Then:
  - `virsh qemu-agent-command <vm> '{"execute":"guest-ping"}'`;
  - read a file with `guest-file-open` / `guest-file-read` (base64), e.g. `/etc/passwd` to find the account name;
  - `virsh set-user-password <vm> <user> <password>` resets a forgotten password, with SELinux labels kept.
- **Move or rename a VM** while it's shut off: `virsh vol-create-from <pool> <vol.xml> <vol> --inputpool <old pool>`, then `virt-xml <vm> --edit target=vda --disk path=<new path>`; boot it before deleting the old volume. `virsh domrename` keeps the old name on the NVRAM file in `/var/lib/libvirt/qemu/nvram/`, which still works.
- **Grow a disk** (*Nobara*: its updater wants about 16.5 GiB free on `/`, and its installer puts an 8.8 GB swap partition after `/`, with `resume=` on the kernel command line):
  1. VM running: `swapoff`, remove the swap line from `/etc/fstab`, `grubby --update-kernel=ALL --remove-args=resume=UUID=<uuid>`, remove it from `/etc/default/grub` and `/etc/kernel/cmdline` too, then `sfdisk --delete /dev/vda 4`. Zram swap stays.
  2. VM off: `virsh vol-resize --pool ic-test-vms <vm>.qcow2 64G`.
  3. VM running: `sfdisk --relocate gpt-bak-std /dev/vda`, `echo ', +' | sfdisk -N 3 --no-reread --force /dev/vda`, `partx -u /dev/vda`, `btrfs filesystem resize max /`.

## Reach it
- The IP comes from `virsh domifaddr <vm>`. Wait for boot with a loop on it (and on port 22), not with sleeps. The DHCP lease kept each VM's address across boots.
- **SSH with a dedicated key**, never your own, in `~/.local/state/input-configurator/test-vms/` (`$XDG_STATE_HOME`): the key, `known_hosts` (host keys stored under the VM's name with `HostKeyAlias`, so an address change doesn't matter) and `config`, rewritten with each VM's address whenever the runner boots it.
  - **Connect by name:** `ssh -F ~/.local/state/input-configurator/test-vms/config ic-<name>`. A bare IP would fall back to your own ssh settings. The runner itself passes `-F /dev/null` and every option on the command line.
  - **ssh reads a relative `Include` in a `-F` file from `~/.ssh`**, not from that file's folder: write absolute paths.
  - A missing key is regenerated, and installed with the password through `SSH_ASKPASS` + `SSH_ASKPASS_REQUIRE=force` (no terminal needed), when `harness` is rebuilt.
  - **Once on Bazzite, right after port 22 opened, both the key and the password were refused**; the next try worked. Cause unknown: the runner retries the key for 30 s, and the password three times.
- `sshd` is enabled in the VM once, by hand: `sudo systemctl enable --now sshd`.
- **The VM can't reach the host:** the libvirt firewall zone blocks VM-to-host traffic, and the host firewall must not be changed. Serve test files *inside* the VM, e.g. the release mock: copy the folder over, then `systemd-run --user --unit=<name> python3 -m http.server -d <dir> --bind 127.0.0.1 8765`.

## Run tests in it
- **Revert first** (the runner does it): with the VM shut off, `virsh snapshot-revert <vm> harness`. Snapshots of a VM that's off are internal disk snapshots: the UEFI variables (boot entries) aren't included. A new one: `virsh snapshot-create-as <vm> <name> "<description>"`, VM off.
- **Root over SSH:** `pkexec` finds no polkit agent in an SSH session ("No authentication agent found"). In `harness`, the polkit rule makes it pass with no agent: use `pkexec … </dev/null`, with absolute paths. From `clean`, only `echo <password> | sudo -S -p "" …` works, and the report says this path differs from the clicked one. A first run with the real `pkexec` prompt is a click in the VM's desktop, by a person.
- **The user's graphical session** (tray, `systemctl --user`) belongs to the user logged in on the VM's screen; in `harness` that's the test user (autologin). SSH as the same user reaches the same user manager. Check with `loginctl show-seat seat0 -p ActiveSession`, then that session's `Name`.
- **Autologin:** the KDE VMs use Plasma Login Manager (`plasmalogin`, not SDDM): a drop-in `/etc/plasmalogin.conf.d/*.conf` with `[Autologin]`, `User=` and `Session=plasma`. Fedora GNOME: `AutomaticLoginEnable=True` and `AutomaticLogin=` under `[daemon]` in `/etc/gdm/custom.conf`. Nobara's installer had already turned it on; Bazzite's hadn't.
- **Which desktop the session runs, over SSH:** `XDG_CURRENT_DESKTOP` isn't set there. Read it from `systemctl --user show-environment`, which the graphical session fills in. `loginctl show-session <id> -p Desktop` is empty for GDM's autologin (*Fedora GNOME*); Plasma Login Manager sets it (`KDE`).
- **Bazzite specifics** (*Bazzite*):
  - `/usr/local` is a symlink to `/var/usrlocal`. Never compare a program's own path with `/usr/local/…`.
  - `df /` shows 0 free: the root is a read-only system image. Check free space on `/var`.
  - SELinux is enforcing. Check `ls -Z` after a root step, and look for denials with `journalctl -b | grep avc`.
  - A program from `~/Downloads` asks "Would you like to launch this file?" with KDE's default settings.
- **Simulated devices** (uinput, uhid) go only in the test VMs, never on the host's desktop (`AGENTS.md` Safety); `ic-sim` refuses to create them elsewhere.
  - `cargo xtask test 2` sets them up: `tools/test-vm/run/setup-layer2.sh` installs a udev rule giving the seat user's ACL to nodes whose `phys` is `ic-sim/*` and to `/dev/uinput` (the app's rule leaves virtual devices out), then plays each scenario as the test user, with both service builds on `PATH`.
  - **`uinput` isn't loaded at boot on Nobara**: `/sys/devices/virtual/misc/uinput` is missing until `modprobe uinput`.
  - **Simulated HID devices** (uhid): `setup-layer2.sh` also runs `modprobe uhid`. To give a uhid-made hidraw node an ACL, match `SUBSYSTEM=="hidraw", DEVPATH=="/devices/virtual/misc/uhid/*"`; a rule on the parent HID device's `HID_PHYS` through `IMPORT{parent}` gave none. Use the virtual bus: on its real bus and ids a simulated Naga gets OpenRazer's driver on *Bazzite*, which ships it.
  - `/dev/uinput`'s ACL goes to the user owning seat0, never to an SSH user: with nobody logged in, it's the greeter's user (`plasmalogin`). Hence autologin in `harness`.
  - To recompute an ACL from the rules in effect: `setfacl -b <node>`, then `udevadm trigger --action=change <sysfs path>` and `udevadm settle`.
- **Hiding other packages' access rules** (access tests): `pkexec sh ~/ic-test/run/hide-access-rules.sh`. It hid 30 files on Nobara, 56 on Bazzite, 15 on Fedora KDE and 12 on Fedora GNOME. The uinput ones: KDE Connect's on every KDE VM, plus linux-cec's and game-devices-udev's on Bazzite; none on GNOME, where nothing gives the user `/dev/uinput`.

## Pass a real USB device to a VM
Learnt in the M2 helper spike (an Xbox pad and the Xbox Wireless Adapter). The host loses the device while the VM has it: agree a time with whoever uses it first.
- Attach and give back: `virsh -c qemu:///system attach-device <vm> <xml> --live` and `detach-device` with the same file, which holds `<hostdev mode='subsystem' type='usb' managed='yes'><source><vendor id='0x045e'/><product id='0x02ea'/></source></hostdev>`.
- **xone doesn't work through passthrough.** The adapter (`045e:02fe`) loaded its firmware but the pad never connected, pairing included; the pad on a USB cable got a GIP bus from `xone_wired` but never registered on it. Use the **wired pad with `xpad`** instead (in the VM: `modprobe -r xone_wired; modprobe xpad`, then `echo 0`, then `echo 1`, into `/sys/bus/usb/devices/<port>/authorized` so the pad is probed again). On *Bazzite* `xpad` takes it directly.
- **Don't pass the adapter again without someone at hand to replug it:** after the VM released it, the host couldn't enumerate it (`Invalid ep0 maxpacket`) until it was unplugged and plugged back in.
- *Nobara* VMs have no xone. The same kernel as the reference machine lets its modules be copied into `/lib/modules/$(uname -r)/extra/` with `depmod -a`, gone at the next revert. A VM binds the adapter to `mt76x2u` (Wi-Fi) first; `xone_dongle` takes it after `modprobe -r mt76x2u`, the adapter's id written to `/sys/bus/usb/drivers/xone-dongle/new_id` and the device re-authorized, and wants its firmware as `xone_dongle_02fe.bin`.
- InputPlumber is active in the *Nobara* VM (a fresh Nobara install) and inactive in the *Bazzite* VM; neither took the `xpad` pad.

## Run the service on the host's desktop
- Only commands that read: `--list`, or the service itself with no command, which reads keyboards for the emergency stop but grabs nothing. Simulated devices and grabs stay in the VMs; `--test-grab` on real hardware is for a person, on a checklist. Give it scratch folders: `XDG_STATE_HOME=<scratchpad>/state` and `XDG_RUNTIME_DIR=/run/user/<uid>/<name>` (mode 0700), and remove the runtime folder afterwards.
- **A Unix socket path must be shorter than 108 bytes:** a scratchpad path is too long for `service.sock`, hence `/run/user/<uid>/<name>`.
- **Anything that crashes on the desktop pops a crash-reporter notification** on that desktop: say right away what it was. (Piping the service's stderr into `head` once crashed it, which found a real bug, since fixed.)

## Scripts that parse virsh
- Set `LC_ALL=C`, so parsed output doesn't depend on the user's locale: here `LC_NUMERIC` changed its numbers (`64,00 GiB`).
- With `set -o pipefail`, never `virsh … | grep -q`: grep exits at the first match, virsh gets a broken pipe and the pipeline fails. Capture the output first (`out=$(virsh …)`), then match it.

## Suspend a VM (*Nobara*)
- `pkexec systemctl suspend` (an SSH session alone may not suspend). The VMs suspend to idle even though their domain disables S3, and their monotonic clock keeps counting while asleep.
- **Nothing in the VM wakes it**, not even an RTC alarm (`/sys/class/rtc/rtc0/wakealarm`): from the host, `virsh -c qemu:///system send-key <vm> KEY_LEFTSHIFT`. So suspend can't be part of a scenario, and an `ssh … suspend` hangs until the wake: run it in the background with a `timeout`.
- Around suspend and resume, logind marks the session inactive for about 180 ms (a virtual terminal switch).

## After use
- Shut it down: `virsh shutdown <vm>`, then loop on `virsh domstate <vm>` until `shut off`. *Nobara* ignores that ACPI request: use `virsh shutdown <vm> --mode agent` (also tried on Fedora KDE).
- Report any change made to the VM's configuration (firmware, channels, passwords, disks) to whoever owns the VMs.
