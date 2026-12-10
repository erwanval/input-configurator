# Test fixtures

Configuration folders that layer 2 scenarios install as `~/.config/input-configurator/` in the
test VMs (`run/use-config.sh <name>`, ADR 0012), and one for the author's hardware checklist. Ids are short readable names, which the app
accepts like UUIDs (`SPEC.md` §6.5).

| Folder | Used by | Holds |
|---|---|---|
| `config-remap/` | `remap.toml` | "Games" (Naga side panel and G910 keys remapped) and "Desktop" (nothing) |
| `config-g-keys/` | `g-keys.toml` | "G-keys" (G2 → A, M1 → B, MR → next profile, nothing else on the G910) and "Desktop" (nothing) |
| `config-panels/` | `panels.toml` | "Panels": the Naga's side 1 sends A on the 12-button panel and B on the 7-button panel |
| `config-dpi/` | `dpi.toml` | "DPI": Naga stages 800 / 1800 / 3200, starting on stage 2; side 5 next stage, side 6 holds stage 1, side 1 → A; DPI notifications on |
| `config-pad/` | `pad.toml`, `coop.toml`, `pad-moved.toml` | "Pad": the Xbox pad's LT presses A, X types A, RB keeps RB with turbo; "Desktop" (nothing) |
| `config-slots/` | `slots-forget.toml`, `slots-move.toml` | "Pads": both Xbox pad slots on "Pad" (X presses A on the virtual pad); slot 2 is named "Guest pad" |
| `config-c1/` | `controller1.toml` | "C1": the G910's A key presses A on Controller 1, the pad has no preset; "Desktop" (nothing) |
| `config-macros/` | `macros.toml` | "Macros": the Naga's side 1–5 play macros (the mockup's "Interact + dodge" once, a loop while held, a loop until pressed again, the macro pointer, a run stopped by side 6's switch to "Desktop"); the G910's A plays controller steps on Controller 1 |
| `config-abs/` | `kwin-bridge.toml` | "Absolute": the Naga's side 1 moves the cursor to 100,150 then 400,300; side 2 to 9000,9000 (off-screen) |
| `config-record/` | `recording.toml` | "Record": the Naga's side 1 sends Ctrl+C, its pointer and the G910 stay native; mouse movement and cursor positions recorded |
| `config-quick/` | `quick-record.toml` | "Quick": the G910's A sends B, the Naga is native; the quick-record shortcut is Ctrl+Alt+R |
| `config-tray/` | `tray.toml` | nine profiles, "Profile 1" to "Profile 9", with nothing in them: the tray lists the first seven |
| `config-broken-settings/` | `remap.toml` | an unreadable `settings.toml` |
| `config-broken/` | `broken-files.toml` | one file of each kind the scenario breaks by hand: "Games" (the Naga on "Action", side 1 → Ctrl+C), "Desktop", the macro "Copy", the Naga's slot 1 named "Main mouse", a custom profile order |
| `config-checklist-m3/` | the author's M3 hardware checklist (not a scenario) | "M3 checklist": the Naga's side 1–4 play `interact-dodge` (once, loop while held) and `build-order` (once, loop until pressed again with 500 ms between loops); MR is the quick-record shortcut (the G910 on a preset with no changes, which unlocks the keyboard so MR reports), with mouse movement and click positions; "Desktop" (nothing) |
| `config-checklist/` | the author's M1 hardware checklist (not a scenario) | "Checklist": the Naga's side panel (shortcut, turbo, toggle, toggle-turbo, disabled) and two G910 keys (mute, next profile); "Desktop" (nothing) |
