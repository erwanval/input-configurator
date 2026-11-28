# Example files (ADR 0015 and ADR 0018)

Examples of the configuration schema (ADR 0015, T4) and the device definition format (ADR 0018, T7) for the three reference devices. They aren't loaded by the app.

| Folder | Holds | Real location |
|---|---|---|
| `config/` | settings, profiles, presets, a macro, device settings | `~/.config/input-configurator/` |
| `state/` | the service's state file | `$XDG_STATE_HOME/input-configurator/` |
| `devices/` | shipped definitions of the Naga Trinity, the G910 and the Xbox One controller | `data/devices/` in the repository (M0) |
| `virtual-pads/` | the default virtual pad identity | `data/virtual-pads/` (M0) |

- M0 moves `devices/` and `virtual-pads/` to `data/` and adds tests that parse every file here with the real code, so the examples can't drift from the schema.
- The drawings (`.svg`) aren't here: M0 converts the mockup's drawings to the format in ADR 0018.
- Ids are made-up UUIDs. Values marked "to check" are verified in the roadmap item named next to them.
