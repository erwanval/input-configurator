---
name: input-configurator-spec-review
description: Use when recording answers to input-configurator SPEC.md, ROADMAP.md, or spec open points ([OPEN], "clarify", gap review), or when proposing, writing or indexing an ADR in docs/adr/.
category: spec-review
---

# Recording spec decisions (input-configurator)

The rules are in `AGENTS.md` (Recording decisions, Working with the author, Privacy, Git). ADR criteria, lifecycle, template and index are in `docs/adr/README.md`. This skill only holds lessons on applying them well.

Write only the answers the author actually gave into `SPEC.md`. Anything unresolved stays as an inline `**[OPEN]**` marker. The exception is an explicit blanket instruction such as "go with your recommendation": then apply the recommendation for the items it covers, and list each of them in the reply as author-delegated, so the author can revert any of them. If the wording you record differs from the recommended wording (a label, a default name), say so in that reply and offer the recommended wording as the revert.

## Working through open points
- When recording answers, work the open points one at a time, in the order the author gives them: present one item's options and recommendation, wait for the answer, record it, then move on. For a review pass that only asks for gaps, list all points first (see Review passes). End each reply with the list of items still marked `[OPEN]`.
- If the author writes "clarify" on an item, explain it first (the options and a recommendation, with reasons) and leave that item unedited.
- When the author answers with a combination ("a mix of both"), restate the exact combined rule and record it; do not collapse it to one of the offered options.
- When the author mentions a future device or feature in passing, ask where it belongs (v1, post-v1, roadmap, or not at all) before writing it into the spec.

## Review passes (asked to find gaps, no edits)
- A review pass only reports. Do not edit SPEC.md, ROADMAP.md or ADRs until the author answers. Put every point in one numbered list, grouped (contradictions, gaps that block implementation, wording, later), each with a recommendation (**Rec**) and its reason. End by asking the author to answer by number, in any order. Record the answers one at a time, as in "Working through open points".
- Unless the author asks for a blind review, read the latest `docs/progress/` entry to see what earlier reviews raised. A point raised before is listed again, marked "raised before", whenever the spec still has no clear answer to it. Drop it only when the spec now answers it clearly.
- In a blind review, read only the files under review (no progress logs, no earlier review notes), and say so at the top of the reply.
- Test every "behaves exactly like X" or "same as Y" claim by listing the side effects the non-default input adds (a preset that unlocks G-keys or sets a DPI stage can change the device's status label). Equivalence claims are the most common contradictions.
- Where the spec is silent on a number, range or default, propose a value and mark it as a recommendation, not a fact.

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
- When an answer removes the premise of a recorded rationale (e.g. "several GUI clients" once only one GUI is allowed), grep SPEC.md, ROADMAP.md and the ADRs for the premise words and rewrite the reason sentence as well as the rule. Accepted ADRs get a dated Amendments entry, not a body edit.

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

## Wrap-up log
- The progress log is committed with the work it closes, so its Next steps must not describe that commit's own git steps (e.g. "squash this branch and merge it into `main`"); those go stale on `main` as soon as it lands. Next steps name roadmap item IDs, as `docs/progress/README.md` requires.

## Editing mechanics
- For edits that touch several anchors in SPEC.md or ROADMAP.md, apply them in one script that asserts each old string occurs exactly once, so a stale anchor fails loudly. Collect every mismatch first, and write a file only when the whole batch passes. A script that writes partial results leaves the tree half-edited. Afterwards grep for `[OPEN]`, ignoring the status line that explains the marker.
- When you replace a spec line that lists several items (settings, options, buttons), carry every item of the old line into the new one. Check the mockup's matching card first (e.g. "Window & startup" in `mockups/v3/index.html`) and confirm each control is still in the spec.
- When you insert into a numbered list in SPEC.md (e.g. the §7 UX principles), renumber it and check the sequence with grep before reporting.
- After a batch, grep the key phrase of each new rule. A rule stated in two bullets (e.g. a "fewer stages" fallback repeated in the starting-stage bullet and in the new stage bullet) is a defect: keep it in one bullet and point to it from the other.
