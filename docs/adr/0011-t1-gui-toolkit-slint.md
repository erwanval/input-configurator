# ADR 0011: T1 — the GUI is built with Slint

- **Status:** Accepted (2026-11-27). To verify: a screen reader (Orca) with Slint's AccessKit output (M4).
- **Related:** `SPEC.md` §6.4, §7; `ROADMAP.md` T0, T1, M4, M6; ADR 0002 (pure-Rust GUI, no WebKit); spike report `spikes/t0/README.md`.

## Context

ADR 0002 requires a pure-Rust GUI with no WebKit; iced and Slint were the candidates. Spike T0 built the same screen with each: the Devices tab of mockup v3 with the device drawing, the button editor, a drag-to-reorder profile list, filter fields, the xdg-desktop-portal folder picker, and light/dark following the system. Both builds shared one toolkit-neutral crate for the model, drawings and hit-testing, so only UI code differed. The author tried both on the reference machine.

Findings (details and sources in `spikes/t0/README.md`):
- **Look and behaviour:** both reproduced the mockup closely. The author found no difference in the drawing, callouts, capture field, dragging, folder picker, resizing or text fields.
- **Keyboard navigation**, which SPEC §7.2 expects outside the drawing:
  - iced 0.14 lets only text fields take focus. It doesn't bind Tab, buttons have no focused state, `pick_list` can't be used from the keyboard, and it has no screen-reader support. Adding navigation means a focus list kept by hand on every screen (about 1–2 days, plus our own drop-down).
  - Slint 1.19 has Tab / Shift+Tab traversal built in, and screen-reader support through AccessKit on Linux. The spike's prototype took about three lines per control (about a day for the app).
- **Footprint on the reference machine:**
  - Slint with its software renderer: about 80 MB of memory and about 2 % of a core with an animation running.
  - iced with wgpu: about 211 MB, mostly GPU driver mappings. Its CPU fallback (tiny-skia) used about 50 % of a core.
  - Stripped GUI size, with the updater: 21.2 MB (Slint), 24.3 MB (iced).
- **System integration:** Slint follows the system light/dark setting by itself, and its portal dialogs are attached to the window. iced needed the `ashpd` crate for the theme and couldn't attach the dialog.
- **Licence:** iced is MIT. Slint is offered under GPLv3, or under its Royalty-free License 2.0. Section 2 of the latter allows distribution if the app displays "the `AboutSlint` widget in an "About" screen or dialog that is accessible from the top level menu", or shows a badge on a public web page. The repository is private, so the web-page badge isn't available.

## Decision

- **Slint** (1.19 at the time of writing) with its Rust API. The UI lives in `.slint` files compiled by `slint-build`, and the logic in Rust.
- **Rendering:** the winit backend with Slint's **software renderer**. It looked the same as femtovg (OpenGL) in the spike, with a smaller binary, less memory and less CPU.
- **Licence:** the **Royalty-free License 2.0**. The app's Settings tab has an *About* card, reachable from the top-level tabs, that shows the `AboutSlint` widget. The project's own source stays MIT.
- **Widgets:** our own, drawn in the app's palette, because the std-widgets' colours can't be set (their `Palette` properties are read-only). Every control we draw must:
  - take keyboard focus (a `FocusScope`, with a focus ring shown only when the focus came from the keyboard);
  - be activated with Enter or Space, and use arrows inside lists and grids;
  - carry an accessible role and label.
- **Light/dark:** follow Slint's system colour scheme, with the user's override. The text selection colours are set explicitly in both palettes, because the spike's defaults were hard to read.
- **Models:** list models are updated in place, never rebuilt on refresh, or keyboard focus is lost on every change.
- **Build:**
  - The `accessibility` feature is on.
  - fontconfig is loaded at run time (`fontique` with `fontconfig-dlopen`), so no `-devel` package is needed to build.
  - The GUI is built on the old glibc baseline, as the service is (ADR 0010).
- **Portal dialogs:** `rfd` with its `xdg-portal` and `wayland` features.

## Rejected options

| Option | Why not |
|---|---|
| **iced 0.14** (the author's first preference; MIT, plain Rust) | Keyboard navigation and drop-downs would be ours to build and keep up to date by hand on every screen, with no screen-reader support. It also used more memory with wgpu, or much more CPU with its software fallback, and couldn't attach the portal dialog to the window. It matched Slint in everything else. |
| Slint under **GPLv3** | The shipped binary would be under GPLv3 terms. The royalty-free licence keeps everything as it is for the price of an *About Slint* card. |
| Slint **std-widgets** with a built-in style | Their colours can't follow our palette (mockup v3, M6). Keyboard focus is cheap to add to our own widgets. |
| Slint with **femtovg** (OpenGL) | Same look as the software renderer, but 147–208 MB of memory and about 10 % of a core for one pulsing dot. Skia or femtovg can come back if a screen proves too slow in software. |
| GTK4, Tauri | Already rejected by ADR 0002. |

## Consequences

- The GUI is written in two languages: `.slint` markup and Rust. Contributors and agents must know both.
- Every control we draw needs the focus and accessibility pattern above. The pattern is small, but every new widget must include it.
- **Licence obligation:** the *About Slint* card must ship in every release (M4 Settings, M6 visual pass). A future Slint version under different terms needs a fresh check before upgrading. A pinned version keeps its own licence.
- Agents testing the GUI use Slint's in-app snapshots (`Window::take_snapshot`), never a desktop screenshot tool, which can capture other windows.
- M4 step 0 (the v4 mockup) should show the About card and a keyboard focus ring.

## Amendments

### 2026-12-07 (file pickers)
From ROADMAP M4 step 5 (`SPEC.md` §5.1 Export and import: "system folder picker", "pick a file"). Slint has no file dialog, so:
- **The GUI asks the XDG desktop portal** (`org.freedesktop.portal.FileChooser`, `OpenFile`, with `directory` for the export's folder and an `*.icx` filter for an import) over D-Bus, with the zbus version the service already uses (ADR 0016), so the lock file gains no crate. KDE shows its own dialog. The call blocks until the `Response` signal, so it runs on a thread and the window takes the answer on its timer.
- **Without a portal** the GUI says the system file picker isn't available; the export's folder can still be typed in its field.
- **Tests never open it**: the picker is a trait, which layer 3 tests answer with a fake (`AGENTS.md`: no windows on the author's desktop).
- Rejected: **the `rfd` crate**, which reaches the same portal through `ashpd` and a second async runtime, for one call; **a typed path only**, which the spec rules out ("system folder picker").
