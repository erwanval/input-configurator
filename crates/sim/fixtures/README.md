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
| `config-c1/` | `controller1.toml` | "C1": the G910's A key presses A on Controller 1, the pad has no preset; "Desktop" (nothing) |
| `config-broken-settings/` | `remap.toml` | an unreadable `settings.toml` |
| `config-checklist/` | the author's M1 hardware checklist (not a scenario) | "Checklist": the Naga's side panel (shortcut, turbo, toggle, toggle-turbo, disabled) and two G910 keys (mute, next profile); "Desktop" (nothing) |
