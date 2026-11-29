# Test fixtures

Configuration folders that layer 2 scenarios install as `~/.config/input-configurator/` in the
test VMs (`run/use-config.sh <name>`, ADR 0012), and one for the author's hardware checklist. Ids are short readable names, which the app
accepts like UUIDs (`SPEC.md` §6.5).

| Folder | Used by | Holds |
|---|---|---|
| `config-remap/` | `remap.toml` | "Games" (Naga side panel and G910 keys remapped) and "Desktop" (nothing) |
| `config-broken-settings/` | `remap.toml` | an unreadable `settings.toml` |
| `config-checklist/` | the author's M1 hardware checklist (not a scenario) | "Checklist": the Naga's side panel (shortcut, turbo, toggle, toggle-turbo, disabled) and two G910 keys (mute, next profile); "Desktop" (nothing) |
