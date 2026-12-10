# Input Configurator: rules for agents and contributors

A Linux app to remap keyboard, mouse and controller buttons, with ease of use as the top priority. Rust, MIT licence. It's a personal project shared with a few friends, and one author makes the decisions.

`CLAUDE.md` only imports this file. Anything an agent or contributor must know lives here or in the files listed below, never in a tool's local memory.

## Documents and their roles

Each fact lives in one place. Elsewhere, link to it instead of copying it.

| File | Holds | Does not hold |
|---|---|---|
| `README.md` | What the app is, its status, how to install and use it | Rules for contributors |
| `AGENTS.md` | Reading order, safety, privacy and process rules | Product behaviour |
| `SPEC.md` | **What** the product must do. §5.2 holds the normative behaviour rules | Reasons and rejected options (→ ADR) |
| `docs/adr/` | **Why**: one technical choice per file, with the options rejected | Behaviour rules (→ SPEC §5.2) |
| `ROADMAP.md` | **In what order**: items with "Read first", "Done when" and a status | Decisions, process rules |
| `spikes/README.md` | Verified hardware facts, and facts not verified yet | Status, to-do lists (→ ROADMAP) |
| `docs/progress/` | What happened on each working day | Plans beyond the next steps |
| `docs/research/` | Background studies. Not normative | |
| `docs/examples/` | Example configuration files for the schema ADR (0015) | The schema itself (→ that ADR) |
| `data/` | Shipped data: device definitions, virtual pad identities (ADR 0018), the systemd user unit (`systemd/`) | Their format (→ ADR 0018), the unit's settings (→ SPEC §5.2) |
| `mockups/v4/` | The UX reference (open `index.html` in a browser; the review panel below the window reaches states you can't click to). If it disagrees with SPEC, SPEC wins. `v1/` to `v3/` are superseded history | |

## Read before doing anything

1. `ROADMAP.md`: the item you are working on, its "Read first" list and its "Done when".
2. `SPEC.md`: at least the sections that the item lists.
3. `spikes/README.md`: verified hardware facts (device nodes, HID++ and Razer reports, permissions, latency). Don't re-derive them; the spike scripts are reference implementations.
4. `docs/adr/README.md`: the technical decisions already taken.

**The progress log** (`docs/progress/`, latest file) says where things stand: what earlier sessions did, what they left unverified, and their next steps. It isn't required reading. Read it when your task needs that context, e.g. resuming unfinished work, or checking which review points are still unanswered. Skip it when the author asks for a blind review.

If the spec doesn't answer a question, **ask the author**, then record the answer (see "Recording decisions"). Don't silently invent behaviour.

## Reference test machine

- Nobara (Fedora-based), KDE Plasma 6 Wayland, two 1920×1080 screens (3840×1080 layout), **AZERTY** keyboard layout (catches keycode-vs-keysym bugs).
- Razer Naga Trinity (`1532:0067`), Logitech G910 (`046d:c335`), Xbox One controller through the Xbox Wireless Adapter (`xone` driver, pad `045e:02ea`).
- Test game for controllers: Ember Knights (Steam, Proton, Steam Input disabled).
- **Test VMs** under libvirt on the reference machine, for system tests and simulated devices (ADR 0012): Nobara KDE and Bazzite KDE on every run, Fedora KDE at each milestone's end, Fedora GNOME before a release. How to drive them: the `test-vm` skill. Start only the ones a run needs, and shut them down after use.

## Safety rules for real input devices

Breaking these can leave the author without a working keyboard.
- Each grab targets **one evdev node**, chosen by VID:PID + USB interface (`phys` suffix `/inputN`), **never by name** and never a whole device at once. Experimental tools grab one node at a time.
- Every grab is released on every exit path. Experimental tools also get a hard timeout and stop on the **Pause** key.
- Never grab a keyboard unless the emergency stop (hold Ctrl+Alt+Backspace for 2 s) works.
- Device state changes (G910 G-key software mode) are undone on exit.
- Controllers hidden by the root helper are restored on every exit path, including a crash of the service or the helper (ADR 0001).
- Never write to device firmware or onboard memory (Razer/Logitech) unless the roadmap item explicitly says so, and then only after reading the current value first, with the author present.
- Simulated input devices (uinput, uhid) and root steps run only in the test VMs, never on the author's desktop: the desktop would receive simulated keys as real input (ADR 0012).
  - Exception, from ROADMAP M2 step 7: the controller helper's install on the reference machine (its binary and units, as the root step of first run will do). The author runs it from commands the agent gives, with the commands to remove it; the agent never runs root commands there.

## Privacy

Tracked files must be safe to share. They never contain:
- names, contact details, nationality, spoken language or any other detail about a person. Write "the author";
- personal paths or files (`/home/<user>/…`, "the author's `~/.config/…`"). Write `~/.config/…`;
- device serial numbers (sysfs `uniq` values). Write whether the value is unique per unit;
- verbatim quotes from conversations;
- keystroke logs. They go in the git-ignored `spikes/logs/`.

## Working with the author

- Challenge the author: point out wrong assumptions and propose better options, with reasons. The author makes the final call.
- Restate an answer you read as ambiguous before acting on it. A terse "yes" to your own paraphrase is not a confirmation.
- **Don't wait on the author when a tool can check it.** Run checks through the test harness (ADR 0012) first. If a check could be automated but the tool doesn't exist yet, propose building it. The author's checklist covers only what needs a person: real hardware, games, look and feel, acceptance. Keep it short, batched, and give exact commands: what to run, what to press, what to report.
- **Never show windows on the author's desktop.** Run GUIs headless (Slint's testing backend), in a virtual KWin (`kwin_wayland --virtual`, own D-Bus session) or in a test VM. Desktop screenshot tools are off limits: they capture the author's other windows. Ask first if a visible window is unavoidable.

## Recording decisions

- **Behaviour** goes in `SPEC.md` (§5.2 is normative). Unresolved points stay as inline **[OPEN]** markers.
- **Technical choices:** when a decision is a choice between alternatives that a future session might undo without knowing why, propose an ADR with a one-line reason. Write it only after the author agrees. Procedure and template: `docs/adr/README.md`.
- **ADRs are immutable once accepted.** A *Proposed* ADR can be edited freely. Once *Accepted*, its body is frozen, and the only changes allowed are:
  - the Status line gets "Superseded by ADR NNNN (date)", or "Partly superseded by ADR NNNN (date)" naming the point it replaces;
  - a dated `## Amendments` section at the end;
  - fixing broken links.

  Amend to add detail or to resolve an [OPEN] point. Supersede (with a new ADR) when the decision itself changes.

## Progress log

- One file per day that had work: `docs/progress/YYYY-MM-DD.md`, dated by the day the session **started** (a session that runs past midnight stays in the same file). One `## <branch>` section per session. If the file already exists, add to it.
- It is written at **wrap-up** only, never after each step. Wrap-up happens when the author says the work is done or asks to wrap up, or when the agent thinks the task is done: the agent then proposes the log and writes it only if the author agrees.
- The log is committed with the commit that closes the work. Template: `docs/progress/README.md`.

## Git

- Commit only when asked, on a branch, never on `main`. Branches are squash-merged.
- Once a branch is squash-merged into `main`, delete it, locally and on the remote if it was pushed. First check that the squash commit is on `main`: git doesn't see a squash-merged branch as merged, so `git branch -d` refuses it and `-D` is needed.
- Stage files by name, never with `git add -A` or `git add .`.
- When work changes a roadmap item's status, update its status in `ROADMAP.md` in the same commit.

## Agent tooling files

- Under `.claude/`, only the `SKILL.md` files in `.claude/skills/` are tracked. Everything else (autoharness state, skill `references/`, ledgers, sidecars) is git-ignored.
- Before staging a new or changed `SKILL.md`, show its diff to the author and check it against the Privacy rules.
- Project rules belong in this file, not in a skill. A skill holds only how-to lessons, and links here for the rules.
- No tool writes skills on its own. When a session teaches a reusable how-to, the agent proposes a new skill or an update (one line of reason each), checks every claim in it against what actually happened, and writes it after the author agrees.
