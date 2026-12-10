# input-configurator

Remap keyboard, mouse and game-controller buttons on Linux, with ease of use as the top priority: see your device, click the button, choose what it does.

**Status:** work in progress. Remapping (keyboards, mice, controllers), macros and the GUI are done and used on the reference machine (ROADMAP M0 to M4). M5, the download, first-run setup and in-app updates, is under way: no release is published yet. The roadmap is in `ROADMAP.md`.

MIT licence.

## Install

Made for **Fedora and Bazzite** with KDE Plasma (other desktops should work, without some extras), on x86_64. One person per computer installs it: other accounts can use the computer as usual, but the system parts below are shared.

**Quick install:** in a terminal (Konsole), as yourself, not root:

```sh
curl -fsSL https://raw.githubusercontent.com/erwanval/input-configurator/main/install.sh | sh
```

It downloads the latest release, checks its signature if `minisign` is installed, and installs it as step 3 below does: a password prompt opens once, for the system parts. If the app is already installed, it updates it instead. You can read [`install.sh`](install.sh) first.

**Or by hand:**

1. Download `input-configurator-<version>.tar.gz` from the releases page and extract it.
2. Open `input-configurator` in the extracted folder (KDE may ask "Would you like to launch this file?": yes).
3. Click **Install**. The app copies itself into `~/.local/share/input-configurator/`, adds itself to the menu, and starts its remapping service with your session. Then it asks for your password **once**, for two system parts:
   - **a device access rule** (`/etc/udev/rules.d/70-input-configurator.rules`): lets the app read your keyboards, mice and controllers and create its virtual devices. That's the same access as being in the `input` group;
   - **the controller helper** (`/usr/local/libexec/input-configurator/`), the only part that runs as root. It **only** hides a remapped controller from games, so they see just its virtual pad, hands the app that controller's input, and shows the controller again when remapping stops, the app quits or crashes. It never reads what you press, never touches keyboards or mice, never uses the network, and stores nothing outside `/run`. Its code is `crates/helper/`.

   If you cancel the password prompt, the app still installs: keyboards and mice may already work, a device the app can't open offers **Fix device access**, and controllers are remapped with a silent "ghost" copy visible to games until you install the helper from the controller's view.
4. You can delete the archive and the extracted folder.

**Updates:** Settings → Updates checks the releases page (also when the app starts, unless you turn it off) and installs a new version in one click, after checking its signature. A backup of your configuration is saved first. Remapping stops for a moment and controllers reconnect, so update outside a game. If the new version doesn't start within 10 seconds, the previous one comes back by itself.

## Good to know

- **Emergency stop:** hold **Ctrl+Alt+Backspace** for 2 seconds on any keyboard. Every device goes back to normal and remapping pauses until you resume it from the tray or the window. On a keyboard the app doesn't remap, the focused program also receives that key combination (harmless in a KDE session).
- **Steam Input** can stay on: games see the app's virtual Xbox 360 pad, and Steam lists one controller. Steam Input's own remapping on top of the app's should work as on any Xbox 360 pad, but wasn't tried.
- **Bazzite Game Mode:** configure in Desktop mode. In Game Mode the service keeps applying your last profile, but there's no tray icon, no notifications, and macros can't move the pointer to absolute positions.
- **Online games** may treat turbo, toggle-repeat and macros as cheating. That's up to each game.
- **OpenRazer, Solaar and OpenRGB** may conflict with the app on the same device (DPI, G-keys, lighting modes). **InputPlumber** (Bazzite) may grab controllers first: the controller view says so.

## Go back to an older version

The app never downgrades itself. To go back: Settings → **Uninstall**, keeping your configuration; install the older release; then Settings → Backups → **Restore** the `before-update-<old>-<new>-…` backup that the update saved, which brings back your configuration and settings in the older format.

## Uninstall

Settings → **Uninstall**. It stops remapping and gives every device back (G910 hardware mode, mouse DPI, controllers visible again), then removes the app, its menu entry and its service. Two checkboxes: "Also remove the system parts" (one password prompt; uncheck it if another account here uses the app) and "Also delete my configuration" (off by default: it stays in `~/.config/input-configurator/`). If you cancel the password prompt, the app shows the commands that remove what's left. Device access granted by the removed rule may last until the devices are replugged or the computer restarts.

## Contributing

This is a personal project before anything else: issues and pull requests are welcome, and are handled on a best-effort basis, when time allows.

Start with `AGENTS.md`: it's the entry point for agents and humans alike, with the reading order, the safety rules for real input devices, and how work is recorded.

- **Building, running from source and testing:** `docs/development.md`. In short: rustup, `sudo dnf install systemd-devel libxkbcommon-devel fontconfig-devel`, then `cargo xtask ci`.
- **Making a release** (the author): `docs/releasing.md`.
