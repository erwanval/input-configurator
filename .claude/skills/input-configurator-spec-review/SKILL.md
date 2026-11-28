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
- Before asking the author about a point, grep `SPEC.md`, `ROADMAP.md` and the ADRs for the topic words and read what they already say. A question the spec answers is a defect in the review: the author points out that the spec already covers it. Quote the existing rule with its § number in the reply, then ask only about what it leaves open.

## Review passes (asked to find gaps, no edits)
- A review pass only reports. Do not edit SPEC.md, ROADMAP.md or ADRs until the author answers, unless the author has asked for the agreed fixes to be applied (see the merge bullet below). Put every point in one numbered list, grouped (contradictions, gaps that block implementation, wording, later), each with a recommendation (**Rec**) and its reason. End by asking the author to answer by number, in any order. Record the answers one at a time, as in "Working through open points".
- Unless the author asks for a blind review, read the latest `docs/progress/` entry to see what earlier reviews raised. A point raised before is listed again, marked "raised before", whenever the spec still has no clear answer to it. Drop it only when the spec now answers it clearly.
- In a blind review, read only the files under review (no progress logs, no earlier review notes), and say so at the top of the reply.
- When the author asks for several blind reviewers in parallel, launch them all in one batch, with no reviewer reading another's output. Give each a different emphasis lens (SPEC-internal contradictions; roadmap walk and runtime state machines; user journeys against the mockup; Linux input stack and hardware facts against `spikes/README.md`; persisted data, lifecycles and ADR drift), while each still reads the whole set.
- Require every reviewer to answer in one schema: Contradictions, Blocking gaps, Lower priority, each finding with Where (§ and exact quotes), Problem, Rec and Confidence. Require a grep of SPEC, ROADMAP and the ADRs before reporting any gap.
- Merge the reports by point, not by reviewer: note how many reviewers raised each point, keep the strongest Rec, and drop what a reviewer retracted. Save each report's digest to the scratchpad as it returns, so the merge survives a context summary. Without an apply instruction, the merged report is review-only and waits for the author's answers. When the author asks to apply the agreed fixes, apply only points that at least 2 reviewers raised with the same Rec. Give each point raised by one reviewer, or with tied Recs, to a verifier agent (launched in one batch, one expert lens per agent, each given the list of fixes already applied) that checks it against SPEC, ROADMAP, the ADRs and the progress logs, and returns a verdict (real, partly real, false positive, already decided), a Rec and whether the author must decide. Verifiers also catch conflicts with the fixes already applied: fix those at once and say so. Then list the verified points for the author, split into decisions (each with a recommended answer) and points needing no decision, and apply them only after the author answers.
- Test every "behaves exactly like X" or "same as Y" claim by listing the side effects the non-default input adds (a preset that unlocks G-keys or sets a DPI stage can change the device's status label). Equivalence claims are the most common contradictions.
- Where the spec is silent on a number, range or default, propose a value and mark it as a recommendation, not a fact.
- For each rule that says a device or state "returns to" its old place (slot, serial memory), check what happens when another device has taken that place meanwhile. The spec needs a named fallback (e.g. lowest free slot) and a rule for which place the memory follows.
- Check every delete, unbind and cleanup flow against the create and first-run defaults. A deletion should leave the same state that creating a new item gives (e.g. "No preset (except Global buttons)") unless the spec states why it differs.
- For any virtual device whose capabilities (keys, axis ranges) are fixed when the kernel device is created, check every live-edit rule that adds an output later. Name a creation-time superset or a recreate step; "add it live" is a gap.
- A tie-break that depends on enumeration order (two identical devices on one adapter, same port path) must survive a service restart, or the spec must say what swaps when it does not.

## Designing options
- Stress-test each option for dead ends: ask "from this state, can a button still get the user back?" The "no preset" and profile-switch cases were only caught by walking the states, not by reading the rule.
- When the author says an issue keeps coming back and needs rework before a decision (e.g. multi-controller identity, flagged at every review), do not edit SPEC.md for the redesign. Reply with the technical facts the author asked for: the concrete scenarios, the spec's current rule for each (with §), what the proposed structure changes, and the specific decisions still open. Edit only the answers the author gives back. Keep rough redesign ideas in the reply until the author chooses one.
- Before proposing options for a control that emits nothing in some state, search SPEC.md for the same case already decided (e.g. the Naga 2-button panel, "not supported yet") and offer that treatment first.
- Scope a setting to the physical object that owns the control (per device, next to the button in the Devices tab), not to a global list in Settings. Ask which devices lack a control before proposing a global one.
- GUI labels describe what the app actually does to the device, not what it is meant to do. "Native" means the app does not touch the device at all; a state that interferes is labelled as interfering, even when it only interferes on some buttons.
- No confirmation prompts on a clean exit (e.g. the tray's *Quit*). Before writing any confirmation step into the spec, check §7 "Safe by default" and ask.
- When the author picks the simpler option and asks whether switching to the richer one later would be a big rework, answer with a table of what would change (identity, extra device nodes, game tests, GUI) and its effort, then name the one or two constraints that keep the switch cheap now (e.g. read a device's identity from its definition data, not from code). Record those constraints in the spec and in the ADR amendment, not only in the reply. A richer option that is a different, larger job (e.g. full HID emulation) goes to the post-v1 backlog as its own step.

## Spec, roadmap and mockup consistency
- When a decision changes a topic, grep `ROADMAP.md` for the same topic and fix its references in the same pass (the tray appeared in T1 and M4.6 as well as §7.10).
- When a decision moves a backlog item into v1 or makes it redundant, delete the old roadmap line in the same pass so it is not listed twice.
- When the author asks for one term everywhere (e.g. "Global button"), grep `SPEC.md` and `ROADMAP.md` for every variant (including "global", "every profile") and rename them in one pass. If a rename changes a label the author chose, say so and offer to revert it.
- When the author's wording for a setting differs from the mockup's label for the same control, use the mockup's label, state the difference, and offer to switch to the author's wording.
- When a decision needs a UI change that the mockup does not show, add a roadmap step to update the mockup before GUI code; do not patch the mockup from the spec alone.
- A decision about a device's virtual identity or a control's placement touches several places. Before calling it recorded, list each one and grep it: the SPEC rule (and any other § that quotes it), the post-v1 backlog line, the roadmap item that owns it (e.g. T7), the mockup-update step's list (M4 step 0), and any ADR amendment. A rule goes in the section of the flow that performs the action (an import check belongs under Import, not under Backups, which only lists saved files); move it there and grep that the old section no longer carries it.
- Reading `mockups/v3/index.html`: its JS is minified onto very long lines, so a plain grep returns whole lines. Strip tags first (`sed 's/<[^>]*>/ /g'`), grep for the visible text, and cap line width with `cut -c1-250` before reading a range with `sed -n`.
- Button, action and behaviour labels are JS constants in the mockup (`ACTIONS`, `BEH`, `BEH_MACRO`, near line 555). Read them before reporting that a spec term differs from the UI label (e.g. the spec's "Turbo" or "Toggle-turbo" against the mockup's "Repeat while held" or "Toggle repeat"), and report the mismatch with the mockup's exact wording.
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
- Parse every TOML example (ADR code blocks and `docs/examples/` files, e.g. with `tomllib`) before reporting it. A top-level key written after a `[table]` header silently becomes part of that table: an `inputs = [...]` list placed after `[roles]` was read as `roles.inputs`.

## Wrap-up log
- The progress log is committed with the work it closes, so its Next steps must not describe that commit's own git steps (e.g. "squash this branch and merge it into `main`"); those go stale on `main` as soon as it lands. Next steps name roadmap item IDs, as `docs/progress/README.md` requires.
- Wrap-up = write the progress entry, show the diff of any changed `SKILL.md` (AGENTS.md, Agent tooling files; spec, roadmap and ADR changes were reviewed point by point during the session, so their diffs aren't pasted), and run the AGENTS.md Privacy check on every changed file (no verbatim quotes of the author, no `/home/` paths, no names), fixing every hit. Wrap-up does not commit. A hook can add lines to a tracked skill during a session, so check `git diff` on it at wrap-up.
- Committing, merging to `main` and pushing each need the author's own request (AGENTS.md Git: commit only when asked; branches are squash-merged). An author's "commit" after the wrap-up is that request: commit at once, with no further review step. For a squash or merge, follow the git-history-safety checks and report the new commit hash and any deleted branch.

## Editing mechanics
- For edits that touch several anchors in SPEC.md or ROADMAP.md, apply them in one script that asserts each old string occurs exactly once, so a stale anchor fails loudly. Collect every mismatch first, and write a file only when the whole batch passes. A script that writes partial results leaves the tree half-edited. Afterwards grep for `[OPEN]`, ignoring the status line that explains the marker.
- When you replace a spec line that lists several items (settings, options, buttons), carry every item of the old line into the new one. Check the mockup's matching card first (e.g. "Window & startup" in `mockups/v3/index.html`) and confirm each control is still in the spec.
- When you insert into a numbered list in SPEC.md (e.g. the §7 UX principles), renumber it and check the sequence with grep before reporting.
- After a batch, grep the key phrase of each new rule. A rule stated in two bullets (e.g. a "fewer stages" fallback repeated in the starting-stage bullet and in the new stage bullet) is a defect: keep it in one bullet and point to it from the other.
- Report each file of a batch only as far as its own grep confirms. If the grep for an intended edit returns 0 hits (e.g. an ADR amendment's key phrase), that edit failed: fix it or report it as not done. Never list it as recorded in the reply.
