# Architecture decision records

An ADR records **why** a technical choice was made and which options were rejected, so that a later session does not undo it without knowing why. What the product must do lives in `SPEC.md`; an ADR explains the choices behind it.

## Index

| ADR | Decision | Status |
|---|---|---|
| [0001](0001-root-helper-for-controller-hiding.md) | A small root helper hides remapped controllers from games and restores them on every exit path | Accepted |
| [0002](0002-distribution-self-install-and-signed-updates.md) | A self-installing download into `$HOME` with one-click signed in-app updates; pure-Rust GUI (no WebKit) | Accepted; partly superseded by 0010 |
| [0003](0003-tray-owned-by-the-service.md) | The tray icon belongs to the service (StatusNotifierItem over D-Bus), not to the GUI | Accepted |
| [0004](0004-safety-and-failure-handling.md) | Emergency stop independent of the engine, watchdog, crash-loop guard, saved paused state | Accepted |
| [0005](0005-one-virtual-device-per-physical-device.md) | One virtual device per physical device, with stable names; our own devices are recognised by sysfs path | Accepted |
| [0006](0006-custom-remapping-engine.md) | Custom remapping engine on the `evdev` crate, rather than an existing engine as a backend | Accepted |
| [0007](0007-toml-storage-format.md) | TOML for configuration files and for the `.icx` export | Accepted |
| [0008](0008-user-service-with-udev-rules.md) | A systemd user service with udev `uaccess` rules, not a root system service | Accepted |
| [0009](0009-devices-identified-by-type-and-slot.md) | Devices are identified by type and slot (connection order), never by unit; nothing unit-specific is stored or exported | Accepted |
| [0010](0010-service-links-glibc-and-libudev.md) | The service links glibc and the system libudev; the controller helper is a static musl binary | Accepted |
| [0011](0011-t1-gui-toolkit-slint.md) | T1: the GUI is built with Slint (software renderer, own widgets with keyboard focus, royalty-free licence with the *About Slint* credit) | Accepted |
| [0012](0012-t10-test-harness.md) | T10: tests run without the author: simulated devices in a test VM through the service's test mode, a headless GUI, author checklists only for what needs a person | Accepted |
| [0013](0013-t2-workspace-layout.md) | T2: one Cargo workspace; the pure engine, data model and definitions apart from all I/O; one Cargo command per binary | Accepted |
| [0014](0014-t3-ipc-unix-socket.md) | T3: GUI ↔ service over a Unix socket: a fixed text hello, then length-prefixed JSON frames; one GUI, keystroke streams for it only | Accepted |
| [0015](0015-t4-toml-schema.md) | T4: the configuration schema: one format version, kebab-case keys, item files whose path is their identity, comment-keeping rewrites | Accepted |
| [0016](0016-t5-threads-and-timers.md) | T5: plain threads for input, engine and safety, a small async thread for D-Bus, IPC and files; absolute timer deadlines | Accepted |
| [0017](0017-t6-kde-integration.md) | T6: a generated KWin script reports the cursor (long poll) and the screen layout to the service over D-Bus | Accepted |
| [0018](0018-t7-device-definitions-and-drawings.md) | T7: device definitions in TOML with a restricted SVG drawing; nodes grouped by USB or HID parent; virtual device names and ids | Accepted |
| [0019](0019-t8-logging-and-diagnostics.md) | T8: service logs to the journal, GUI to a file; input events can't be logged; diagnostics as a redacted text report | Accepted |
| [0020](0020-t9-ci-and-releases.md) | T9: CI checks on GitHub Actions; releases built, checked and signed on the author's machine, published in a public releases-only repository | Accepted; partly superseded by 0023 |
| [0021](0021-helper-protocol.md) | Service ↔ root helper: short text commands in length-prefixed frames over a socket-activated Unix socket, open files passed alongside; hides belong to a connection | Accepted |
| [0022](0022-configuration-changes-as-item-batches.md) | The GUI changes the configuration in batches of whole item files, checked against the versions it read; the service writes them and keeps them as undo steps; the rules live in the `model` crate | Accepted |
| [0023](0023-public-source-repository.md) | The source repository is public and holds the releases (replaces ADR 0020's releases-only repository) | Accepted |

Roadmap item T (T1–T10) will add one ADR per technical decision, numbered in sequence like the others; each one's title names its T item, and "ADR Tn" in `ROADMAP.md` means that ADR.

## When to write one

Write an ADR when a decision is a **technical choice between alternatives that a future session might undo without knowing why**. Behaviour rules (press/release pairing, deletion, import conflicts…) belong in `SPEC.md` §5.2 and get no ADR. A detail of a later roadmap item goes in that item's ADR.

The agent proposes candidates, each with a one-line reason, and writes a file only after the author agrees.

## Lifecycle

- **Proposed:** a draft. It can be edited freely until the author accepts it.
- **Accepted:** the body is frozen. The only changes allowed are:
  - the Status line gets "Superseded by ADR NNNN (date)", or "Partly superseded by ADR NNNN (date)" naming the point it replaces;
  - a dated `## Amendments` section at the end;
  - fixing broken links.
- **Amend** to add detail or to resolve an [OPEN] point without reversing the decision. **Supersede** with a new ADR when the decision itself changes; the new ADR says what it replaces in its Status line, and the old ADR's Status line says it is superseded, or partly superseded when only one point is replaced (the index shows it too).

## Writing one

- File name: `NNNN-kebab-title.md`, numbered after the highest existing ADR.
- Use the template below. Keep unresolved questions as inline **[OPEN]** items, as in the spec.
- The Status date is the day the author confirmed the decision. ADRs from the same pass share the same date, unless there's a stated reason.
- After writing it:
  - add a row to the index above;
  - add an "ADR NNNN" pointer to the `SPEC.md` section it constrains, and remove any reasoning that the ADR now holds;
  - link it from the "Read first" list of the `ROADMAP.md` items it affects.
- Leave it uncommitted until the author has read it.

## Template

```markdown
# ADR NNNN: <Decision as a short sentence>

- **Status:** Proposed (YYYY-MM-DD). <Anything still to verify, and where.>
- **Related:** `SPEC.md` §…; `ROADMAP.md` …; ADR …

## Context

<The problem and the constraints, with verified facts and their source.>

## Decision

<What was chosen, precisely enough to implement.>

## Rejected options

| Option | Why not |
|---|---|
| … | … |

## Consequences

<What becomes easier, what becomes harder, what must be verified and when.>
```
