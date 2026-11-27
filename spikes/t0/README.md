# Spike T0: GUI toolkit and packaging

Throwaway code for ROADMAP item T0. Nothing here is the M0 skeleton. What it decides goes to ADR T1 (toolkit), the download form (SPEC §2, §6.3), and feeds ADR T9 and M5.

## Layout

| Folder | What |
|---|---|
| `core/` | Toolkit-neutral pieces both GUIs use, so the comparison measures only UI code: drawings loaded from SVG files (`assets/`, a candidate format for T7: hotspots with `data-name`, `data-anchor`, `data-label`, `data-side`), hit-testing (`kurbo`), the mock model, both palettes |
| `gui-iced/` | The screen in iced 0.14 (own Cargo workspace) |
| `gui-slint/` | The same screen in Slint 1.19 (own Cargo workspace) |
| `service/` | Hello-world service built as ADR 0010 says: libudev listing and hotplug, tray (`ksni`), the fixed IPC hello, the before-update backup, `Type=notify` |
| `helper/` | Static musl helper: socket-activated hello with `SO_PEERCRED`, `install <folder>` (signature check, no downgrade, temp file + rename, units, `uinput`), `uninstall` |
| `install/` | Library both GUIs call: first run, check, signed update with rollback, relaunch, uninstall. Plus `t0-app` (command-line stand-in for the GUI) and `t0-release` (keygen, pack, publish to the mock, tamper) |
| `build/` | AlmaLinux 8 container (glibc 2.28) and `build.sh` |
| `release/` | The udev rule, the icon, `release.sh` |

## How to run

- Either GUI on its own: `cd gui-iced && cargo run --release` or `cd gui-slint && cargo run --release`.
- A release: `release/release.sh <version> <helper-version> [gui-binary]`, with `T0_GUIS=gui-iced` or `gui-slint` to build that GUI on the old baseline. The key (`build/keys/`, spike only, never a release key), the mock and the outputs are git-ignored.
- The mock GitHub Releases API: `python3 -m http.server -d build/mock --bind 127.0.0.1 8765`. A build can point elsewhere with `T0_API` (build time) or `IC_T0_API` (run time).
- Test hooks (agents can't click): `T0_AUTO=install|update`, `IC_T0_DECLINE_ROOT=1` (the root step acts as declined), `T0_BROKEN=1` (a release whose service dies at start), iced `T0_SHOT=…`, Slint `T0_SLINT_DEMO=…`, `T0_SLINT_SNAPSHOT=…`, `T0_SLINT_SELFTEST=1`.

## Results

### The two GUIs

Both reproduce the hard parts of mockup v3: the SVG drawing with clickable non-rectangular buttons, leader lines and callouts; the red-dot capture field; drag-to-reorder; filter fields; the portal folder picker; light/dark following the system. Side by side, they are close to the mockup and to each other.

| | iced 0.14 | Slint 1.19 |
|---|---|---|
| UI code (with the Settings page) | 1,840 lines of Rust | 1,560 lines of `.slint` + 780 of Rust |
| Stripped GUI binary, old baseline, with the updater | 24.3 MB | 21.2 MB |
| Release single file (GUI + service + helper) | 26.5 MB | 23.3 MB |
| Crates in `Cargo.lock` | 505 | 571 |
| Clean release build, 20 cores | about 46 s | about 49 s |
| Renderer used | wgpu (GPU) | software |
| Idle RSS | about 211 MB with wgpu (mostly GPU driver mappings), about 80 MB with tiny-skia | about 80 MB (femtovg: 147–208 MB) |
| Idle CPU, pulsing dot on | about 2 % (wgpu); about 50 % with tiny-skia | about 2 % (femtovg: about 10 %) |
| Linked libraries (old baseline) | glibc 2.28 (libc, libm, libdl, libpthread), libgcc_s; Wayland, xkbcommon, GPU loaded at run time | the same; fontconfig also loaded at run time |
| KDE Wayland | server-side decorations, crisp at 2.5× | the same |
| Licence | MIT | GPLv3, or Royalty-free 2.0 with attribution (below) |

What each made hard:
- **iced:**
  - No anchored popup: the profile menu is a window-level layer placed by hand, about 40 px off.
  - No drag-and-drop: drag-to-reorder is about 40 lines of our own.
  - Callouts are widgets pinned in a `stack`, with a fixed height.
  - The portal dialog isn't modal: iced gives no Wayland handle to pass to the portal.
  - The tiny-skia fallback is CPU-heavy.
- **Slint:**
  - Following the system theme and using our own palette together meant drawing every widget ourselves (combo, field, segmented control, switch, button).
  - Hover over a drawing comes one tick late.
  - No dashed borders.
  - `for` can't go in a GridLayout, so grids are placed by hand.
  - Fontconfig needs a direct dependency on `fontique` to load at run time (else `fontconfig-devel` is needed to build).
  - On the plus side: the portal dialog is modal (xdg-foreign), and the theme follows the system out of the box.

**Slint's licence** (`LICENSES/LicenseRef-Slint-Royalty-free-2.0.md`, §2 Attribution): the app may be distributed if it either "(a) Display the `AboutSlint` widget in an "About" screen or dialog that is accessible from the top level menu of the Application. In the absence of such a screen or dialog, display the widget in the "Splash Screen" of the Application." or "(b) Display the Slint attribution badge on a public webpage, preferably where the binaries of your Application can be downloaded from". The repo is private, so (a) applies: an *AboutSlint* card in Settings. The alternative is GPLv3 for the shipped binary.

### Packaging, verified on the reference machine

| Check | Result |
|---|---|
| Service built per ADR 0010 | 1.6 MB; needs glibc ≤ 2.28, `libudev.so.1` and **`libgcc_s.so.1`** (Rust's std links it on every glibc target; every glibc distro has it) |
| Helper | Static-pie musl, 473 KB; the build is reproducible (same checksum twice), so an unchanged helper never asks for root |
| First run from the downloaded single file (`t0-app`, iced, Slint) | Version folder, `current`, menu entry, icon, user unit, `enable --now`, then the GUI replaces itself with the installed copy |
| Update, from the command line and from each GUI started the way the tray's *Open* does (`systemd-run --user`, own unit) | Signature checked, the old service writes the backup, clean stop, `current` switched, the new service answers within 10 s, the GUI relaunches inside its own unit |
| Tampered release | Refused, nothing changed |
| New service dies at start | Rolled back by itself: old `current`, old service running, the new folder removed |
| Helper changed, root prompt declined | Whole update cancelled, nothing replaced |
| Tray icon, IPC hello, udev listing, clean exit on SIGTERM | Work |

Bugs found and fixed:
- **Half-line reads in the IPC client.** The service wrote its hello with several `write()` calls, so a single client `read()` could see part of the line. Each line now goes out in one write, and the client reads by line. M0's IPC (T3) must frame its messages.
- **A first run taken for an installed copy** when `versions/` didn't exist yet.

### Download form: `.tar.gz` (decided)

The spike's code uses a single file (the GUI with a tar payload appended and a 16-byte trailer), and the archive tests wrapped that file in a `.tar.gz`. Tried by the author:
- **Bazzite VM, default KDE settings:** double-clicking the downloaded single file (not executable, as a browser leaves it) asks "Would you like to launch this file?"; *Launch* runs it and Dolphin sets its executable bit. The extracted archive asks the same question. Both work.
- **Reference machine:** both open "Choose Application", because its Dolphin is set to open executables instead of running them (`~/.config/kiorc`, `[Executable scripts] behaviourOnLaunch=open`). A user setting, not a property of the file.
- Sizes: 22.3 MB as a single file, 10.1 MB as `.tar.gz`.

The author chose the **`.tar.gz`**: extracting is a standard step, and it's half the size. SPEC §2, §6.3 and the ADR 0002 amendment record it. M5's install code reads the binaries from the extracted folder instead of a payload, and the updater downloads and extracts the same archive.

### Bazzite VM (Bazzite 42, glibc 2.41, SELinux enforcing)

Run by the author with clicks, checked over SSH:
- **First run with the root step** (Slint build): one `pkexec` prompt.
  - The helper lands in `/usr/local/libexec/input-configurator/` (`usr_t`).
  - Units, udev rule (`udev_rules_t`) and the `modules-load.d` entry land in `/etc`. `restorecon` gives the right labels.
  - The helper socket is enabled and answers with the client's uid.
  - The user gets ACLs on `/dev/uinput` and the input nodes.
  - The tray icon appears, and *Open* starts the GUI. No SELinux denials.
- **Update 1.0.0 → 1.1.0 with a changed helper:** the installed helper's install mode checked the signatures and installed helper 2, and the window came back on 1.1.0.
- **No-downgrade bug found and fixed:** the helper compared its own path with `/usr/local/libexec/…`, but on Bazzite `/usr/local` is a symlink to `/var/usrlocal`, so the check never ran and helper 1 installed over helper 2. It now refuses any helper older than itself. Checked afterwards on the VM:
  - helper 1 or 2 over helper 3: refused;
  - a udev rule changed after signing: refused;
  - a rule replaced by a symlink: refused.
- **VM setup note:** with Secure Boot on, the VM stops at a `grub>` prompt ("bad shim signature"): Bazzite's kernel is signed with Universal Blue's key, which must be enrolled (MOK) on first boot. The test VM runs without Secure Boot. Real machines with Secure Boot go through Bazzite's MOK step; the app loads no kernel module.

### Keyboard navigation (author's finding, then a check per toolkit)

Neither spike had keyboard navigation, although SPEC §7.2 expects the keyboard to work normally outside the drawing.
- **iced 0.14:**
  - Only text fields take focus. Tab isn't bound; buttons have no focused state; `pick_list` can't be used from the keyboard; no screen-reader support.
  - A prototype with its own focus list per screen, a ring, arrows and Enter/Space took about 230 lines. The whole app: about 1–2 days, every new widget added to the focus list by hand, plus our own drop-down.
- **Slint 1.19:**
  - Tab / Shift+Tab traversal is built in (every `FocusScope` and `TextInput`); std-widgets handle Enter/Space and arrows; AccessKit screen-reader support works on Linux.
  - The spike lost this by drawing its own widgets: std-widget colours can't be set to our palette.
  - A prototype with a shared zero-size `FocusScope` per control, a ring shown only on keyboard focus, roles and labels took about 260 lines. The whole app: about a day.
  - Models must be updated in place, or focus is lost on every refresh.

### Other author observations

- Folder picker, resizing, scrolling and text fields behave the same in both builds.
- In Slint, selected text is hard to read with our palette: the selection colours must be set explicitly.
- iced renders slightly larger at the same font size, and both can be adjusted.

## Not verified yet

- The tray's *Open* was used by the author on the VM; the update from a tray-opened GUI on the reference machine was emulated with the same `systemd-run` command.
- Orca with Slint's AccessKit output.
- Live progress during an update: both GUIs show the log only at the end.
- The helper's socket unit lacks `RemoveOnStop=yes`: after `uninstall`, the socket file stays in `/run` until the next reboot (harmless, but M2's unit should set it).

## Author checklist

Done: both GUIs tried, the tray and update on the reference machine, the download test on both systems, the first run and update on the Bazzite VM. Left: **choose a toolkit** (ADR T1).
