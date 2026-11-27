---
name: test-vm
description: Use when creating, starting, reaching or running tests in the input-configurator test VMs (libvirt: Nobara, Bazzite, Fedora KDE and GNOME), including install, update and root-step tests and simulated devices.
category: testing
---

# Driving the test VMs (input-configurator)

The rules are in `AGENTS.md` (Reference test machine, Safety, Working with the author) and ADR 0012, which lists the VMs and when each runs. This skill holds only how-to lessons. They come from spike T0, which used only the Bazzite VM: lessons marked *Bazzite* may differ on the others, and lessons marked *planned* aren't tried yet.

## Create or recover it
- libvirt system connection: `virsh -c qemu:///system …`. The author's user can manage domains without a prompt.
- *Planned:* create VM disks in a storage pool on the data disk, not in the default pool on the system disk (about 35 GB per installed VM, plus snapshots).
- **Create without Secure Boot** (*Bazzite*; Fedora and Nobara kernels are signed with keys the default firmware trusts, to check). The Bazzite kernel is signed with Universal Blue's key. With Secure Boot on, the installed system stops at a `grub>` prompt ("bad shim signature") until that key is enrolled (MOK) on first boot. In `virt-install`: `--boot uefi,firmware.feature0.name=secure-boot,firmware.feature0.enabled=no,firmware.feature1.name=enrolled-keys,firmware.feature1.enabled=no`. For an existing VM, switch the loader to `OVMF_CODE_4M.qcow2` with `virt-xml --edit --boot …`, then `virsh start --reset-nvram`.
- The installer itself needs the author's clicks. Ask the author to create a user and remember its password.
- **See the VM's screen without the author's desktop:** `virsh screenshot <vm> file.ppm`, then convert to PNG and read it. It shows only the VM.
- **Type on the VM console** (e.g. GRUB): `virsh send-key <vm> KEY_…`, one call per key, with US key names (`KEY_LEFTSHIFT KEY_9` for `(`). Useful for `ls (hd0,gpt2)/` or `configfile` at a `grub>` prompt.
- **The guest agent** is in Bazzite. Add the channel live: `virsh attach-device <vm> <xml> --live --config` with `<channel type='unix'><target type='virtio' name='org.qemu.guest_agent.0'/></channel>`. Then:
  - `virsh qemu-agent-command <vm> '{"execute":"guest-ping"}'`;
  - read a file with `guest-file-open` / `guest-file-read` (base64), e.g. `/etc/passwd` to find the account name;
  - `virsh set-user-password <vm> <user> <password>` resets a forgotten password, with SELinux labels kept.

## Reach it
- The IP comes from `virsh domifaddr <vm>`. Wait for boot with a loop on it, not with sleeps.
- **SSH with a dedicated key**, never the author's own:
  - keep the key, an ssh `config` (with `IdentitiesOnly yes` and its own `UserKnownHostsFile`) and the known-hosts file in the scratchpad;
  - install the key once with `SSH_ASKPASS=<script that echoes the password> SSH_ASKPASS_REQUIRE=force setsid -w ssh-copy-id -F <config> -i <key>.pub vm`.
- The author enables `sshd` in the VM once: `sudo systemctl enable --now sshd`.
- **The VM can't reach the host:** the libvirt firewall zone blocks VM-to-host traffic, and the host firewall must not be changed. Serve test files *inside* the VM, e.g. the release mock: copy the folder over, then `systemd-run --user --unit=<name> python3 -m http.server -d <dir> --bind 127.0.0.1 8765`.

## Run tests in it
- **Root over SSH:** `pkexec` finds no polkit agent in an SSH session. Until the VM's polkit rule exists (ADR 0012, *planned*), a scripted root step uses `sudo -S` with the VM password, and the report says this path differs from the clicked one. A first run with the real `pkexec` prompt is a click in the VM's desktop, by the author.
- **The user's graphical session** (tray, `systemctl --user`) belongs to the user logged in on the VM's screen. SSH as the same user reaches the same user manager.
- **Bazzite specifics** (*Bazzite*):
  - `/usr/local` is a symlink to `/var/usrlocal`. Never compare a program's own path with `/usr/local/…`.
  - SELinux is enforcing. Check `ls -Z` after a root step, and look for denials with `journalctl -b | grep avc`.
  - A program from `~/Downloads` asks "Would you like to launch this file?" with KDE's default settings.
- **Simulated devices** (uinput, uhid) go only in the test VMs, never on the author's desktop (`AGENTS.md` Safety).
- *Planned* (ADR 0012): revert to a clean libvirt snapshot before each run; check the exact snapshot commands when first used, since snapshots with UEFI NVRAM may need care.

## After use
- Shut it down: `virsh shutdown <vm>`, then loop on `virsh domstate <vm>` until `shut off`.
- Report any change made to the VM's configuration (firmware, channels, passwords) to the author.
