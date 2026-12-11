# Changelog

One section per release, newest first. `cargo xtask release <version>` publishes the section of its version as the release notes, which the app shows before an update (ADR 0020).

## 0.1.1

- Tray icon: a left click opens the window, or brings it to the front; a right click opens the menu.
- Macros: the recorder's options are greyed out while a recording runs. They're read when it starts, so changing them midway did nothing while looking like it did.

## 0.1.0

First release.

- Remap keyboard, mouse and controller buttons by clicking them on a drawing of the device: keys, combinations, mouse buttons, wheel, controller buttons, macros, profile and preset switches, DPI stages; turbo and toggle-repeat.
- Presets per device type, profiles for a whole setup, Global buttons, conversion between devices.
- Macros: record, edit step by step, loop.
- Razer Naga Trinity (side panels, DPI), Logitech G910 (G-keys), Xbox One controller (virtual Xbox 360 pad, the real one hidden from games), and generic keyboards, mice and pads.
- Tray icon, emergency stop (hold Ctrl+Alt+Backspace for 2 s), backups, export and import.
- One-click signed updates and an uninstaller.
