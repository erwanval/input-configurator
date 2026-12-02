# ADR 0016: T5 — plain threads for input, engine and safety; a small async thread for D-Bus, IPC and files

- **Status:** Accepted (2026-11-28). To measure in M1: added latency on the reference machine (target < 1 ms), idle CPU and memory.
- **Related:** `SPEC.md` §5.1 Safety, §5.2 (Behaviours, Macros, Emergency stop and failures, Profiles and state), §6.1, §6.2; `ROADMAP.md` T5, M0, M1; ADRs 0003, 0004, 0006, 0013 (T2), 0014 (T3).

## Context

What the service must do at once (`SPEC.md`):
- read every evdev node and the vendor hidraw nodes, check the emergency stop **before** the engine, and never wait for the engine (§5.2 Emergency stop and failures);
- run the engine: mappings, turbo, toggles, macros, with **< 1 ms added latency** (§6.1) and timers that **don't drift**;
- finish a full release within **200 ms** of an emergency stop, or save the paused state and exit with an error code;
- feed the systemd watchdog every second, but only while the readers and the engine both made progress in the last 2 s;
- serve the tray and notifications (D-Bus), logind (suspend, session changes), the KWin script (ADR 0017), the GUI and CLI (ADR 0014), the root helper, udev hotplug and file watching (`inotify`);
- stay small: < 10 MB of memory, about 0 % CPU when idle.

Facts: `zbus` and `ksni` are async libraries; both run on `async-io` without Tokio (spike T0 used `ksni` with `async-io`). The Python spike's remap path added a median of 59 µs. The kernel releases grabs only when the process dies, not when it hangs (ADR 0004).

## Decision

### Threads
The service runs a fixed set of threads. Only the control thread is async.

| Thread | Owns | Waits on |
|---|---|---|
| **Reader** | Every open evdev file. Checks the emergency combo per device, holds back Backspace (§5.2), drops kernel key repeat on grabbed nodes, then hands each event to the engine | `epoll` over the evdev files, with a 1 s timeout |
| **Device** | The vendor hidraw files (HID++, Razer): requests and replies, notifications (G-keys, Naga panel), turned into engine inputs | `epoll` over the hidraw files, its command queue |
| **Engine** | The `core` state machine (ADR 0013) and the uinput files. Writes outputs, grabs and ungrabs, sends commands to the device thread | its input queue, with a timeout at the next timer deadline (at most 1 s) |
| **Safety** | The emergency stop's 200 ms deadline and the forced exit | a condition variable |
| **Control** (async, `async-io`) | D-Bus (tray, notifications, logind, KWin), the IPC server, the helper connection, udev monitor, `inotify`, configuration loading and saving, the watchdog, signals | its futures |

- **Hand-offs** use bounded lock-free queues (`crossbeam-channel`):
  - reader → engine: 4,096 events. The reader uses `try_send` and never blocks. A full queue means the engine is stuck: the reader drops the event, keeps reading (so the emergency stop still works), and the watchdog will fire.
  - control → engine: commands (apply profile, device added with its open files, pause, resume, full release, mapping changed). The engine answers through the control thread's channel.
  - engine → control: state events and IPC stream events (bounded, dropped when full, ADR 0014).
  - The emergency stop has its own channel to the engine, so it never waits behind queued events.
- **The engine is a pure function of its inputs and the time.** The thread around it reads the clock (`CLOCK_MONOTONIC`, through `Instant`), passes `now` into `core`, and performs the outputs and commands that come back. Unit tests drive `core` with fake times (ADR 0012, layer 1).

### Timers without drift
- Every timer is an **absolute deadline**. A turbo started at `t0` with period `p` presses at `t0 + n·p` and releases at `t0 + n·p + p/2`, computed from `t0`, never from "now + p". A random interval draws each period and adds it to the previous deadline.
- After each batch of work, `core` returns its earliest deadline. The engine thread waits on its queue until that instant (`recv_deadline`), then calls `core` with the current time, which fires every deadline that has passed.
- A late wake-up (the system was busy) fires what is due at once and keeps the schedule. After suspend, sources are already stopped (§5.2), so no timer catches up across a suspend.

### Emergency stop
1. The reader detects the 2 s hold. It sets a shared flag, sends `emergency-stop` on the engine's dedicated channel, and wakes the safety thread with a deadline of now + 200 ms.
2. The engine does the full release (§5.2): it cancels macros and repeats, releases outputs, ungrabs, asks the device thread to restore the G910 and the DPI, destroys virtual devices, and sends the helper's un-hide request through the control thread without waiting for it. Then it signals the safety thread.
3. If the safety thread isn't signalled within 200 ms, it writes the paused state (a small `state.toml` write; the file's other values are kept in memory for this) and calls `_exit` with the emergency exit code. The kernel releases the grabs, and the helper un-hides when the connection drops.

The reader never takes a lock the engine holds; the shared flag and the channel are lock-free.

### Watchdog
- The reader and the engine store the time of their last wake-up in an atomic. Both wake at least once a second (their 1 s timeouts).
- The control thread sends `WATCHDOG=1` every second, but only if both times are less than 2 s old. If the control thread itself hangs, nothing is sent either, and systemd kills the service after 5 s (`WatchdogSec=5s`).

### Crash-loop guard (mechanism asked for by `SPEC.md` §5.2)
- Files in `$XDG_RUNTIME_DIR/input-configurator/` (cleared when the user's last session ends, and at reboot):
  - `running`: written at start (pid, start time), removed on a clean exit;
  - `abnormal-exits.toml`: the times of abnormal exits, in `CLOCK_BOOTTIME` seconds (it keeps counting through suspend), with a format version.
- At start, before opening any device: if `running` exists, its time is appended to `abnormal-exits.toml`. Entries older than 5 minutes are dropped. With 3 or more left, the service starts paused, saves the paused state, and shows the notification. Then it writes a new `running`.
- A clean exit (SIGTERM, the tray's *Quit*, the GUI's quit, an update) removes `running` after the full release. The emergency stop's forced exit, a crash, a panic (`panic = "abort"`, ADR 0013) and a watchdog kill all leave it, so they count.
- `--restore-devices` (the unit's `ExecStopPost=`) never touches these files.

### Other rules
- **Signals:** SIGTERM and SIGINT are read by the control thread (`signalfd`), which starts a clean exit: full release, then exit 0. `TimeoutStopSec=5s` kills a stop that hangs (§5.2).
- **Device files** are opened `O_CLOEXEC`, and files received from the helper are marked close-on-exec, so no child process keeps a grab alive (§5.1 Safety).
- **Startup order:** crash-loop guard, G910 back to hardware mode, then the profile (§5.2 Device state after an abnormal exit).
- **`--restore-devices`** runs alone and synchronously, with no threads and a 2 s limit.

## Rejected options

| Option | Why not |
|---|---|
| **Tokio for everything** | A stuck engine task blocks a worker thread, and with a current-thread runtime it blocks everything, the emergency stop included. Keeping the readers and the safety path on their own threads makes the separation ADR 0004 asks for structural. Tokio's timer wheel has 1 ms granularity and adds a large runtime for a handful of fds. |
| **Tokio on the control thread only** | Works, but `zbus` and `ksni` default to `async-io`; a second runtime would add size for no gain. Kept as the fallback if `async-io` causes trouble. |
| **One thread per device** | More threads, more memory, and no benefit: one `epoll` loop reads every node in microseconds (the spike's median was 59 µs in Python). |
| **The emergency stop handled in the engine thread** | It would hang with the engine. ADR 0004 already rejects it. |
| **Relative timers** ("sleep p after each press") | Each wake-up's lateness adds up, so a 100 ms turbo slowly runs slow; absolute deadlines keep the average rate exact. |
| **`timerfd` per timer** | One deadline per engine wake-up, computed by `core`, is simpler to test and needs no file per turbo. |

## Consequences

- `core` exposes `handle(event, now)` and `next_deadline()`; the engine thread is a thin loop around it. All timing behaviour is testable without real time.
- The reader is safety-critical code and must stay small: the combo check, Backspace hold-back, repeat filter and hand-off, nothing else.
- Adding a feature that needs a blocking call (a file, D-Bus, the helper) means putting it on the control thread and sending the engine a command, never calling it from the reader or the engine.
- **To measure in M1:** added latency from the kernel timestamp to the uinput write (target < 1 ms, expected well below), turbo timing accuracy over a minute, idle CPU and memory.
- **To check in M0:** the 200 ms forced exit with a deliberately stuck engine (a test build hook), and the watchdog with a stuck reader, in the test VM.

## Amendments

### 2026-11-28
From building it (ROADMAP M0, step 5), with the author's choices:
- **Exit status:** the emergency stop's forced exit is status **3**.
- **Crash-loop guard:** an abnormal exit is timed when the next start finds its `running` marker, about a second after the exit with `RestartSec=1s`. The guard trips only at a start that follows an abnormal exit, so after the user resumes, a clean restart within the 5 minutes doesn't pause again.
- **Lock-free as planned:** the reader, the engine and the safety thread share atomics (the deadline, the heartbeats) and wake the safety thread with `unpark`. The state file's contents sit behind a mutex the safety thread only `try_lock`s; if it's held, the forced exit writes a minimal state file that says paused.
- **One open file per node**, shared by the reader (which reads it) and the engine thread (which grabs it), since a grab belongs to the open file. The engine thread waits for the virtual device's settle delay (a 500 ms placeholder until M1 measures it) and for no key held, and checks again after grabbing.
- **Test hooks** (Cargo feature `test-hooks`, never in release builds; `--version` lists it): `IC_TEST_STUCK_ENGINE=1` hangs the engine when the stop arrives, `IC_TEST_STUCK_READER=1` hangs the reader 3 s after start. Each fires once per runtime folder, so the restarted service runs normally.
- **Checked in the test VMs** (Nobara KDE, Bazzite KDE): with a stuck engine, the forced exit comes 200–201 ms after the stop and systemd restarts the service paused; with a stuck reader, the watchdog isn't fed and systemd kills the service about 9 s after start (3 s + 2 s + `WatchdogSec=5s`, rounded by the 1 s checks) and restarts it.
- **The logind session** for the runtime files is read from `/run/systemd/users/<uid>` (`DISPLAY=`), a file logind marks as private. M1 replaces it with logind's D-Bus API, which arrives with suspend and session handling.

### 2026-11-29
From building the engine core (ROADMAP M1, step 2), with the author's agreement:
- **The engine thread owns the active configuration.** `core` holds a pure `Session` around the engine: the loaded configuration, the active profile, temporary device presets, the panel in use per slot and the connected devices. It resolves profiles into per-node plans itself, so a profile or preset switch made from a button applies before the very next event, without a round trip through the control thread. The control thread still loads and watches the files and sends the session the configuration, new devices and the profile choices of the tray, the GUI and the CLI; the session reports the profile selected (for the state file) and switches made from buttons (for notifications).
- **Ungrabs that wait:** a grab the plans no longer want is released by the engine thread once none of the node's keys is held, and confirmed to the engine; until then the node's events still reach the engine and follow the new plan (`SPEC.md` §5.2). A full release still ungrabs at once.
- **Random intervals** come from a small deterministic generator inside `core`, seeded by the engine thread, so tests replay a sequence.
- **Late wake-ups:** a turbo cycle whose release time has already passed is skipped rather than played as a zero-length press; operations scheduled at different times always go in separate reports.
- **Actions of later milestones** (controller buttons and DPI in M2, macros in M3) count as changed mappings in M1: their node is grabbed and the input sends nothing until that milestone.
- **Settle delay** (ROADMAP M1 step 3, measured in the test VMs, `spikes/README.md`): KWin opens a new uinput device 1–3.5 ms after udev has processed its event node, but udev takes 25–50 ms on Nobara and about 400 ms on Bazzite. The 500 ms placeholder is replaced by: wait until udev's database entry for the virtual device's event node exists (written just before udev tells libinput), then 50 ms; after 2 s without it, go ahead anyway. The engine thread checks that entry while a grab waits, a small file read in `/run/udev/data`, allowed like the device ioctls. KWin's `deviceAdded` D-Bus signal, the other option considered, works on KDE only and needs the control thread in the path.
- **Reading only what is needed:** keyboard nodes are read all the time (the emergency stop); other nodes only while grabbed, so an untouched mouse costs no wake-ups. The engine thread tells the reader when it grabs or releases such a node; the reader drops what queued up unread before it starts.
- **LED forwarding:** the reader also waits on a second handle of each virtual device's uinput file and hands the LED changes the desktop makes to the engine, which writes them to the real device's nodes.
- **D-Bus** (ROADMAP M1 step 5): zbus 5 on `async-io`, the version `ksni` uses, with zbus's own small executor thread for its connections. The graphical session comes from logind's `User.Display` (no longer from `/run/systemd/users/<uid>`). The control thread follows the session's `Active` property, ignoring inactive periods under 1 s (the session is inactive for a moment around suspend in the test VM), and `PrepareForSleep`, behind a `delay` inhibitor lock. Before releasing that lock it raises its watchdog timeout with `WATCHDOG_USEC` (the monotonic clock may count the time asleep, and systemd would then kill the service on resume, seen in the test VM) and sets 5 s back after resume. Notifications go through one queue, one replaceable notification per kind (paused, switch, files).
- **The emergency stop's deadline** (with the author, `SPEC.md` §5.2): destroying a uinput device takes 50–70 ms on Bazzite, so the virtual devices are destroyed after the engine signals the release to the safety thread, like the helper's un-hide request; the 200 ms cover stopping sources, releasing outputs, ungrabbing, and the G910 and DPI.
- **Measured in M1** (test VM, `spikes/README.md`): added latency median 43 µs, 99th percentile 156 µs, maximum 647 µs; a 100 ms turbo held 60 s ran 601 presses with a mean period of 100.000 ms (standard deviation 0.055 ms); idle, 6.6 MB resident and about 0.03 % CPU. `status` shows the added latency of the last 10,000 events, so the same check runs on hardware.

### 2026-12-01
From the suspend check on the reference machine (ROADMAP M2 step 1, `spikes/README.md`), with the author's agreement:
- **Waits that may span a suspend count only running time.** The kernel froze every process for 11 s while devices suspended and resumed, with the monotonic clock running, so on thaw the 1 s inactive-session grace and the 2 s engine timeout had expired before the engine thread had run, which cost a full release. Those waits now advance in steps of at most 100 ms, and a step that took over 500 ms longer than asked counts only as asked (`crates/service/src/awake.rs`); the watchdog check skips a tick that woke that late, since the threads it checks haven't run yet. The emergency stop's 200 ms deadline is unchanged. The `freeze` scenario plays this with `SIGSTOP` and `SIGCONT`.
- **No release for an inactive session during a suspend** (with the author): NVIDIA's sleep scripts switch to their own virtual terminal about 1.5 s before the freeze and until about 1.3 s after the thaw on the reference machine, so the session is really inactive then. An inactive period doesn't count while a suspend is under way (from `PrepareForSleep(true)` to `PrepareForSleep(false)`) or in the second after it; if the session is still inactive after that, the usual full release follows (`SPEC.md` §5.2 Profiles and state).
- **The device thread** (ROADMAP M2 step 3, with the author): it serves the G910's HID++ node. It puts the keyboard in hardware mode when it's added, sends each request twice at most with 60 ms for a reply (a reply was once lost on hardware), and sends the G-key mode again after resume. A vendor node's grab is the G-key unlock and its ungrab the lock, done at once (the keyboard ends a held G-key itself, ADR 0004 amendment 2026-12-01). The engine thread waits for the keyboard's answer to an unlock or lock, about 140 ms at most, its only wait on another thread: the emergency stop's 200 ms then still cover the lock. `--restore-devices` uses the same requests.
- **The Razer worker** (ROADMAP M2 step 4b, with the author): DPI requests to the Naga run on a thread of their own, since a request blocks in the kernel for up to 5 s when the mouse stops answering. It reads the DPI when the mouse is added, writes queued DPI changes (only the last one per mouse counts), and skips a mouse that stopped answering until it is replugged. The engine never waits for it, the emergency stop included (step 2 of the emergency stop above: the DPI is queued, not waited for; ADR 0004 amendment 2026-12-01); a clean exit waits up to 500 ms for the last writes. Each mouse's own DPI is kept in `$XDG_RUNTIME_DIR/input-configurator/dpi.toml`, tied to the graphical session like the slot map.
- **The reader forwards rumble** (ROADMAP M2 step 5a, with the author): a game's force-feedback requests arrive on the virtual pad's uinput file, which the reader already waits on for LED changes. The reader answers each upload and erase at once (a game waits for the answer, `SPEC.md` §5.2 Controllers) and repeats it on the real pad's evdev file, which it already holds: one ioctl or write per request, never a wait. Effect ids are mapped between the two devices. *Identify*'s two pulses use a file of their own, on a short-lived thread.
- **Virtual pads belong to slots** (ROADMAP M2 step 5b, with the author): a virtual pad has a device id of its own (from `PAD_IDS` up), not the real pad's, so outputs from its real pad and from Controller 1 sources (keyboards, mice) combine on it, and it outlives its real pad. The session, which knows the profile, decides which virtual pads exist and which real pad drives each (`SPEC.md` §5.2 Controllers, rules (a) to (c), the co-op rule, Controller 1 and the slot-less virtual pad's takeover); the engine creates them with a grab or on request and destroys them only when the session drops them or on a full release. The engine thread creates each with the identity of its real pad's type (Xbox 360 by default) and routes its rumble through the reader to the real pad attached at the time. The session reports the slots held by kept virtual pads, and the slot map gives such a slot only to the pad that last filled it, or, for a pad without a usable serial, to the first one that matches nothing else when it is the only such slot of its type (`SPEC.md` §4.2 rule 3).

