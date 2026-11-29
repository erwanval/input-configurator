# Example files (ADR 0015)

Examples of the configuration schema (ADR 0015, T4) for the three reference devices. They aren't loaded by the app. The device definitions (ADR 0018, T7) that used to be here are now the shipped files in `data/devices/` and `data/virtual-pads/`, parsed by the `definitions` crate's tests.

| Folder | Holds | Real location |
|---|---|---|
| `config/` | settings, profiles, presets, a macro, device settings | `~/.config/input-configurator/` |
| `state/` | the service's state file | `$XDG_STATE_HOME/input-configurator/` |

- `crates/model/tests/examples.rs` loads every file in `config/` with the real code, expects no warning, and checks that writing it back unchanged gives the same bytes, so the examples can't drift from the schema.
- The drawings (`.svg`) go next to the definitions in `data/devices/`: ROADMAP M4 converts the mockup's drawings to the format in ADR 0018.
- Ids are made-up UUIDs. Values marked "to check" are verified in the roadmap item named next to them.
