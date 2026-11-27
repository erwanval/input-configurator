# ADR 0002: Distribution as a self-installing download with signed in-app updates

- **Status:** Accepted (2026-11-21). Partly superseded by ADR 0010 (2026-11-27): the service is no longer a fully static musl binary; the rest stands. Replaces the earlier AppImage choice. The exact download form (single file or archive) is settled by spike T0.
- **Related:** `SPEC.md` §2, §6.3, §6.4; `ROADMAP.md` T0, T1, T9, M5; ADR 0001 (root helper).

## Context

AppImage was chosen before the spec was clear. Since then, the requirements have become concrete:

- **Who runs it:** the author and a few friends, on **Fedora and Bazzite** (Bazzite is immutable, and installing packages there means layering, which Bazzite discourages). SteamOS is nice to have.
- **What gets installed:**
  - an always-on **user service** (systemd user unit), which also owns the tray (ADR 0003);
  - a **GUI** that runs only while configuring, and that the tray must always be able to start;
  - **one root step:** the udev rule and the controller helper (ADR 0001).
- **Updates:** either one click inside the app (it downloads and installs the new version itself, like Discord), or the package manager. A link to a release page followed by manual steps is not enough. There are no update servers to build: GitHub Releases is the only infrastructure.
- **Packaging is tied to the GUI toolkit.** A Tauri GUI needs WebKitGTK, which is the main reason AppImage's bundling was needed in the first place. A pure-Rust GUI links almost everything statically and runs as a single binary.

## Decision

- **A release is one download containing two binaries:**
  - the GUI, in **pure Rust with no WebKit**: iced (the author's slight preference) or Slint, chosen by spike T0 and recorded as ADR T1;
  - the service, a **fully static (musl) binary** with no GUI dependency.
- **First run** (the downloaded GUI), no root needed:
  1. copy both binaries to `~/.local/share/input-configurator/bin/`;
  2. write a menu entry (`~/.local/share/applications/`, plus icon);
  3. write the systemd user unit and enable it.

  Then **one `pkexec` prompt** for the udev rule and the root helper. Running a downloaded copy when a version is already installed offers to update it, or opens the installed one.
- **One-click updates:**
  - The GUI checks GitHub Releases when it starts and on demand; the service never polls.
  - *Update* downloads the release and **verifies its minisign signature** (the public key is built into the app). It then replaces both binaries and restarts the service and the GUI. If anything fails, nothing is replaced.
  - `pkexec` is asked again only if the udev rule or the helper changes.
  - GUI and service check each other's version over IPC.

## Rejected options

| Option | Why not |
|---|---|
| **AppImage** (with Tauri) | Bundled WebKitGTK: large, with known graphics-driver problems. A FUSE dependency. Our first run copies the binaries out anyway, so the AppImage would only be an installer. No menu entry by itself. |
| **Flatpak** | The sandbox works against us: it can't see host processes, can't install the udev rule or the helper, and needs full `/dev` access. A Flatpak GUI with a separately installed service means two install methods. |
| **Native RPMs (COPR repo)** | Ideal on Fedora, but Bazzite discourages layering and SteamOS isn't covered. Two install methods for two distros isn't worth it. |
| **Tauri** (any packaging) | WebKitGTK can't be counted on to be installed, and can't be added on Bazzite without layering. |
| **GTK4** | Looks foreign on KDE Plasma, the primary desktop. |

## Consequences

- The same install works on Fedora and Bazzite: everything lives in `$HOME` except the udev rule and the helper.
- **The app is its own update channel.** The minisign private key becomes critical: losing it breaks the update chain, and leaking it lets someone else publish "updates". It needs a backup, and should stay off CI if practical (roadmap T9).
- No integration with `dnf` or rpm-ostree; a COPR repo can still be added later if wanted.
- The UI is rebuilt from the HTML mockups. Their feel and UX must be kept, not their HTML.
- **To verify:** SELinux with a user service run from `$HOME`; that `/etc` and `/usr/local` persist across a Bazzite update; an update from the previous release (roadmap M5).

## Amendments

### 2026-11-22
- The root steps are split, each asked only when needed: the udev rule at first run, only if device access doesn't already work; the controller helper the first time a controller is given a preset (ADR 0001 amendment, `SPEC.md` §6.3). One prompt covers both if they are needed at the same moment.
- The check at start can be turned off: setting "Check for updates when the app starts", default on. Updates are never automatic, and there is no downgrade from the app; the rollback path (uninstall, older download, restore the before-update backup) is in `SPEC.md` §6.3.

### 2026-11-24
- **An update is all or nothing.** When it needs the root prompt (the udev rule or the helper changed) and the user declines it, the whole update is cancelled and nothing is replaced, so the GUI, the service and the helper never run different versions (`SPEC.md` §6.3).

### 2026-11-27
- **When the helper is installed** (replaces the helper half of the 2026-11-22 entry): at first run, per ADR 0001's 2026-11-26 amendment.
- **A release contains three binaries:** the GUI, the service and the controller helper. First run copies the GUI and the service to `~/.local/share/input-configurator/bin/`; the helper is installed root-owned (`SPEC.md` §6.3).
- **The before-update backup** is written before every update by the running (old) service, before the binaries are replaced, so it is in the old file format (`SPEC.md` §5.1 Backups).
- **Install layout:** each version goes in `versions/<version>/`, with a `current` symlink that the unit and the menu entry use. An update switches `current` in one rename and is kept only once the new service answers within 10 s; otherwise it rolls back by itself (`SPEC.md` §6.3).
- **Versions** (replaces the 2026-11-24 "never run different versions"): the GUI and the service always run the same version; the helper has its own protocol version and may stay on an older build while the protocol matches, so most updates need no root prompt.
- **The udev rule is installed at every first run**, in the same prompt as the helper, instead of only when access doesn't already work: on the reference machine, access came from rules that OpenRGB and Steam happen to ship.
- **One installing user per computer** in v1, since the udev rule and the helper are shared.
- **The service is no longer a fully static musl binary:** ADR 0010 replaces that point (glibc and the system `libudev.so.1`; the helper stays static musl).
- **Download form** (settled by spike T0): a `.tar.gz` archive, signed as a whole with minisign; the in-app update downloads the same archive (`SPEC.md` §2, §6.3). A single executable file also worked on KDE (Dolphin offers to launch a downloaded program and sets its executable bit), but the archive was chosen: it is the usual form for a Linux download, and half the size (about 10 MB against 22 MB in the spike).
- **Install folder:** the `bin/` folder named in the "three binaries" bullet above is the `versions/<version>/` folder with its `current` symlink, as the "Install layout" bullet says.
- **GUI toolkit:** Slint, chosen by spike T0 (ADR 0011).
