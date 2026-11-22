# ADR 0006: Custom remapping engine on the `evdev` crate

- **Status:** Accepted (2026-11-22). Records a decision already applied in `SPEC.md` §6.2 since the first spec. The study behind it is dated 2026-11-20.
- **Related:** `SPEC.md` §5.1, §5.2, §6.2; `docs/research/engine-comparison.md`; ADR 0001 (root helper).

## Context

The app needs, for keyboards, mice **and** controllers:
- per-button actions with the Toggle, Turbo and Toggle-turbo behaviours, including on gamepad buttons;
- macros with delays and absolute mouse positions;
- a virtual Xbox pad as output, with the real pad hidden from games;
- device matching by VID:PID + USB interface, never by name;
- live changes from a GUI, plus "press to find" and key capture, which need direct evdev access whatever the engine.

Seven existing engines were compared (`docs/research/engine-comparison.md`): kanata, xremap, makima, InputPlumber, evsieve, keyd, and input-remapper (reference only). **None combines toggle-turbo, gamepad output and controller hiding.** The GUI needs its own evdev code anyway.

## Decision

The service uses **its own remapping engine**, in Rust, built on the `evdev` crate, for keyboards, mice and controllers (option A of the study).
- Controller hiding reimplements **InputPlumber's approach** (udev rules in `/run`, node re-creation) in a small root helper (ADR 0001). We don't run InputPlumber itself.
- kanata is the design reference for later tap-hold and layers, not a backend.
- input-remapper is the reference for UX and semantics.

## Rejected options

| Option | Why not |
|---|---|
| **B.** Own engine for keyboard and mouse, **InputPlumber** for controllers | InputPlumber profiles are pure translation: no turbo, toggle or macros, which v1 requires on controller buttons. It would add a second root daemon we don't control, with grab conflicts. Its behaviour follows a 0.x project. |
| **C.** **kanata** as the keyboard and mouse backend (generated config + TCP) | No gamepad output, no absolute mouse on Linux, devices grabbed by path or name, LGPL. A GUI-to-`.kbd` generator must follow kanata's syntax, and we'd still need our own evdev code for device listing and capture. |
| xremap, makima, keyd as backends | Keyboard-centric: no gamepad output, no toggle or turbo, little or no mouse output. |
| evsieve | Configured through CLI arguments only; turbo exists only in unreleased code; no hiding. |
| input-remapper | Python and GPL; reference only. |

## Consequences

- One Rust codebase: the GUI and the service share the device listing, capture and engine types. The licence stays ours (MIT).
- The most work of all the options. The controller side (virtual pad, hiding helper with reliable cleanup, connection-mode quirks) repeats what InputPlumber already does.
- The engine must be testable without devices (`SPEC.md` §6.2).
- On Bazzite, InputPlumber may already grab controllers. The service detects it and doesn't fight for the device (`SPEC.md` §6.3).
