# ADR 0004: Safety and failure handling

- **Status:** Accepted (2026-11-21).
- **Related:** `SPEC.md` §5.1 Safety, §5.2 (Presses, releases and grabs; Emergency stop and failures; Keys; Profiles and state), §6.5; `CLAUDE.md` safety rules; ADR 0001.
- The exact rules are normative in `SPEC.md` §5.2. This ADR records how they fit together and why.

## Context

The service grabs keyboards, mice and controllers. If it misbehaves, the author can be left without a working keyboard, with stuck keys, or with a controller hidden from every game. Things that can go wrong:
- the service **crashes**;
- the service **hangs** (alive but stuck, so its grabs stay in place);
- it loads a **broken configuration**;
- a **mapping makes the keyboard unusable**;
- a **key stays held** after the action that held it has ended.

The kernel releases grabs only when the grabbing process dies, not when it hangs.

## Decision

1. **An emergency stop that doesn't depend on the engine.**
   - **The combo:** hold Ctrl+Alt+Backspace for 2 s. It is detected on the *physical* keys of every keyboard, at the point where events are read, before the engine.
   - **Swallowing it:** on grabbed keyboards, Backspace is held back so the desktop doesn't act on the combo.
   - **The stop itself:** it first asks the engine to clean up (release everything, restore the G910 and the DPI, un-hide controllers, destroy virtual devices). If that hasn't finished within **200 ms**, the service saves the paused state and **exits at once**: the kernel releases every grab, and the root helper restores hidden controllers when the connection drops (ADR 0001).
2. **Watchdog for hangs.** The engine reports to systemd regularly (`WatchdogSec`). If it stops reporting, systemd kills and restarts the service, which releases the grabs.
3. **Crash-loop guard.** After **3 abnormal exits within 5 minutes**, the service starts paused and shows a notification, instead of grabbing and crashing in a loop.
4. **Broken configuration.**
   - At startup, an unreadable file is skipped and reported, and its devices stay Native: **an invalid configuration never grabs anything**.
   - During a session, the **last good version** stays in use and the error is reported.
   - Files are written atomically.
5. **The paused state is saved**, whether it came from *Pause* or the emergency stop. After a restart the service stays paused until the user resumes, and the tray shows it (ADR 0003).
6. **No stuck keys.**
   - A release always goes to whatever handled the press.
   - Outputs are reference-counted.
   - Everything a source held is released when that source stops: unplug, profile switch, pause, stop, end of a macro run (unsafe macros included).
   - Everything held is also released before a system suspend.
7. **Device state is always restored.**
   - The G910 goes back to hardware mode.
   - DPI is written to the mouse's working memory only, never its onboard storage, and is restored.
   - Controllers hidden by the helper are un-hidden.
   - This happens on every exit path; replugging also resets the device.
8. **Key capture** grabs every keyboard while a key field is listening. The grab ends on capture, on Cancel, when the GUI disconnects, or after **10 s**, and the emergency stop keeps working throughout.
9. **No confirmation dialogs for "dangerous" mappings.** The emergency stop works whatever the mapping, the mouse can still reach the tray and the GUI, and No preset is one click away.

## Rejected options

| Option | Why not |
|---|---|
| Emergency stop handled inside the engine loop | It would hang along with the engine, exactly when it's needed. |
| Relying only on the kernel releasing grabs | That only covers crashes; a hung service keeps its grabs. |
| Restarting without a crash-loop guard | A config that crashes the service makes it grab and crash repeatedly. |
| Not saving the paused state | The author prefers to check the status in the tray, rather than have remapping come back by itself after a restart. |
| A confirmation when a mapping disables keys | Redundant with the emergency stop, and the rule was hard to define. |

## Consequences

- **Architecture:**
  - Input reading and emergency-stop detection run separately from the engine.
  - The forced-exit path must not depend on the engine.
  - The engine is a pure state machine, testable without devices (roadmap T5, M0).
- **Tests:**
  - unit tests for the emergency stop, pause, pairing and reference counting;
  - crash tests: service killed, helper killed, watchdog firing;
  - an author checklist on real hardware before any keyboard is grabbed (M0).
- Any new feature that holds keys, grabs devices or changes device state must fit these rules. The `CLAUDE.md` safety rules are the short version for agents.

## Amendments

### 2026-11-24
- **Full release** is defined once in `SPEC.md` §5.2 (Presses, releases and grabs) and used by pause, the emergency stop, a clean exit and an inactive session.
- **The emergency stop's forced exit** uses an error code. systemd restarts the service, which starts paused (the saved state), and the forced exit counts toward the crash-loop guard.
- **Watchdog:** the engine reports every second, `WatchdogSec=5s`.
- **Device state after a crash or forced exit:** at every start, the service puts the G910 back in hardware mode before applying the profile, and it keeps each mouse's own DPI in `$XDG_RUNTIME_DIR`, so a restart in the same session restores the real value (point 7 above only covered clean exits).
- **Broken files** are never overwritten automatically; an unreadable `settings.toml` at start means starting paused with default settings (`SPEC.md` §5.2 Emergency stop and failures).
- **A profile or preset switch stops toggles, repeats and macros** (point 6), not a button physically held with a *Normal* mapping: its output stays until the button is released, since a release always goes to whatever handled the press (`SPEC.md` §5.2 Presses, releases and grabs).

### 2026-11-26
- **Restart policy:** the user unit uses `Restart=on-failure`, with a systemd start limit loose enough that restarts never stop before the crash-loop guard applies. The emergency stop's forced exit and the watchdog both depend on that restart.
- **The crash-loop guard's paused state is saved** like the others (point 5), so a reboot doesn't restart the loop.
- **Suspend** (point on releases before a system suspend) is not a full release: macros and repeats stop and held outputs are released, but virtual devices are kept and hidden pads stay hidden, so games keep their controllers (`SPEC.md` §5.2 Profiles and state).
- **A broken file during a session** keeps its last good version in use; "never grabs" applies at startup, when there is no good version yet (`SPEC.md` §5.2 Emergency stop and failures).
- **One exception to "never grabs":** a pad whose configuration can't be read at startup is still virtualised, as pure pass-through, when the co-op or Controller 1 rule needs it, so player order holds. It shows Error.
- **Where the paused state is saved:** the paused state and the last active profile now live in a state file outside the configuration folder (`$XDG_STATE_HOME/input-configurator/state.toml`), so a broken `settings.toml` no longer stops pause from being saved. An unreadable `settings.toml` at start still means starting paused, by the author's choice: a safe default whenever the configuration is uncertain, not only because the paused flag used to live there. An unreadable state file also means starting paused (`SPEC.md` §5.2 Emergency stop and failures, §6.5).

### 2026-11-27
- **Key capture** (point 8) grabs every keyboard node **without pointer axes**. A node with both keys and pointer axes is only read, so the pointer and *Cancel* keep working (`SPEC.md` §5.2 Keys and keyboard layout).
- **How the crash-loop guard counts exits:** at start the service writes a "running" marker in `$XDG_RUNTIME_DIR/input-configurator/` and removes it on a clean exit; a marker found at start counts as an abnormal exit (`SPEC.md` §5.2 Emergency stop and failures). Exact mechanism in roadmap T5.
- **What stops a source** (point 6): a change to the mapping of the input that started a toggle, repeat or macro stops it, like a preset switch for that one input; suspend stops every source, and a toggle that stops is off. A held *Normal* button, *Hold for DPI stage* included, lasts until its release (`SPEC.md` §5.2 Presses, releases and grabs).
- **Waiting for released keys** applies to ungrabs and to G-key mode changes as well as grabs; a full release doesn't wait, and key capture's grab never outlives its 10 s.
- **Emergency stop reader:** each node is opened once, and the code that reads the grabbing file checks the combo first; a second file on a grabbed node receives nothing. The watchdog is fed only while the readers and the engine both make progress. The 200 ms limit doesn't wait for the helper's un-hide.
- **Unit settings** are listed in `SPEC.md` §5.2 (start limit 10 in 300 s, `Type=notify`, `TimeoutStopSec=5s`), with an `ExecStopPost=` restore of the G910 and DPI that runs even when no restart follows.

### 2026-12-01
- **G-key mode changes no longer wait for released keys** (replaces that part of the 2026-11-27 entry on waiting; with the author, ROADMAP M2 step 1). On the reference G910, both changes end a G-key held across them: unlocking sends the release of its F-key, locking reports every G-key released and sends no F-key press (`spikes/README.md`). Nothing sticks, while waiting would have delayed the unlock whenever a real F1–F9 key was held, since the service can't tell them from G1–G9 in hardware mode. Grabs and ungrabs still wait.
- **The mice's own DPI isn't part of the emergency stop's 200 ms** (with the author, ROADMAP M2 step 4b): it is queued right after the release and not waited for. The reference Naga once stopped answering every request, each of which the kernel gives up on only after 5 s (`spikes/README.md`); waiting would turn the stop into a forced exit. `--restore-devices` (`ExecStopPost=`) and the next start write it again. The G910's lock is still waited for (`SPEC.md` §5.2 Emergency stop and failures).
