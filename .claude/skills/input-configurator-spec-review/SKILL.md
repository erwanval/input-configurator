---
name: input-configurator-spec-review
description: Use when recording answers to input-configurator SPEC.md, ROADMAP.md, or spec open points ([OPEN], "clarify", gap review), or when proposing, writing or indexing an ADR in docs/adr/.
category: spec-review
---

# Recording spec decisions (input-configurator)

The rules are in `AGENTS.md` (Recording decisions, Working with the author, Privacy, Git). ADR criteria, lifecycle, template and index are in `docs/adr/README.md`. This skill only holds lessons on applying them well.

Write only the answers the author actually gave into `SPEC.md`. Anything unresolved stays as an inline `**[OPEN]**` marker. The exception is an explicit blanket instruction such as "go with your recommendation": then apply the recommendation for the items it covers, and list each of them in the reply as author-delegated, so the author can revert any of them.

## Working through open points
- Work the open points one at a time, in the order the author gives them: present one item's options and recommendation, wait for the answer, record it, then move on. End each reply with the list of items still marked `[OPEN]`.
- If the author writes "clarify" on an item, explain it first (the options and a recommendation, with reasons) and leave that item unedited.
- When the author answers with a combination ("a mix of both"), restate the exact combined rule and record it; do not collapse it to one of the offered options.
- When the author mentions a future device or feature in passing, ask where it belongs (v1, post-v1, roadmap, or not at all) before writing it into the spec.

## Designing options
- Stress-test each option for dead ends: ask "from this state, can a button still get the user back?" The "no preset" and profile-switch cases were only caught by walking the states, not by reading the rule.
- Before proposing options for a control that emits nothing in some state, search SPEC.md for the same case already decided (e.g. the Naga 2-button panel, "not supported yet") and offer that treatment first.
- Scope a setting to the physical object that owns the control (per device, next to the button in the Devices tab), not to a global list in Settings. Ask which devices lack a control before proposing a global one.
- GUI labels describe what the app actually does to the device, not what it is meant to do. "Native" means the app does not touch the device at all; a state that interferes is labelled as interfering, even when it only interferes on some buttons.
- No confirmation prompts on a clean exit (e.g. the tray's *Quit*). Before writing any confirmation step into the spec, check §7 "Safe by default" and ask.

## Spec, roadmap and mockup consistency
- When a decision changes a topic, grep `ROADMAP.md` for the same topic and fix its references in the same pass (the tray appeared in T1 and M4.6 as well as §7.10).
- When a decision moves a backlog item into v1 or makes it redundant, delete the old roadmap line in the same pass so it is not listed twice.
- When the author asks for one term everywhere (e.g. "Global button"), grep `SPEC.md` and `ROADMAP.md` for every variant (including "global", "every profile") and rename them in one pass. If a rename changes a label the author chose, say so and offer to revert it.
- When the author's wording for a setting differs from the mockup's label for the same control, use the mockup's label, state the difference, and offer to switch to the author's wording.
- When a decision needs a UI change that the mockup does not show, add a roadmap step to update the mockup before GUI code; do not patch the mockup from the spec alone.
- Mockup defaults can contradict the spec (e.g. a G-key "Default: Nothing" versus the spec's "emit F1–F9"). Check the mockup against the spec before using it as the reference for a rule.

## Hardware facts
- Check any hardware fact against sysfs or config files before stating it. Verified facts live in `spikes/README.md`.
- When the author reports a hardware check result, record the values and the conditions tested (e.g. "after power cycle", "after moving the adapter to another port") in `spikes/README.md`, never serial numbers, and remove the matching "Not verified yet" entry in the same pass.
- A case the author cannot test (e.g. no second identical controller) is recorded as "supported in theory, untested", with any brand dependence noted, in SPEC.md and `spikes/README.md`.
- A device the author does not own yet gets its facts marked "unverified, to check in the spike" in SPEC.md §4.3, an entry in the "Not verified yet" list of `spikes/README.md`, and a roadmap line saying to spike it once on hand. Never state its behaviour as known.
- Treat a device serial/ID field as unverified until it is shown to differ between units: sysfs values such as `00000000001A` or `00-00-00-00` are placeholders shared by every unit of a model.
- Before matching a device by VID:PID, check whether that ID is one the app itself creates (virtual pads reuse the Xbox 360 id `045e:028e`). Match our own virtual devices by sysfs path and our own phys string, never by ID.

## ADRs
- When a recorded answer contradicts the body of an Accepted ADR, first decide whether the decision itself changed. If it did not, add a dated `## Amendments` entry and leave the body alone. Supersede with a new ADR only when the decision changes. Check the Context, Consequences and Rejected options for the same stale wording.
- Name each amended ADR in the reply, with its amendment date, so the author can check it.

## Editing mechanics
- For edits that touch several anchors in SPEC.md or ROADMAP.md, apply them in one script that asserts each old string occurs exactly once, so a stale anchor fails loudly. Collect every mismatch first, and write a file only when the whole batch passes. A script that writes partial results leaves the tree half-edited. Afterwards grep for `[OPEN]`, ignoring the status line that explains the marker.
- When you replace a spec line that lists several items (settings, options, buttons), carry every item of the old line into the new one. Check the mockup's matching card first (e.g. "Window & startup" in `mockups/v3/index.html`) and confirm each control is still in the spec.
- When you insert into a numbered list in SPEC.md (e.g. the §7 UX principles), renumber it and check the sequence with grep before reporting.
