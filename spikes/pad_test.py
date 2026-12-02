"""Spike: Xbox One controller via the Xbox Wireless Adapter (xone driver).

  python3 pad_test.py probe [seconds]
      List the controller's nodes (evdev, js, hidraw, permissions) and print its events. No grab.
  python3 pad_test.py virtual [seconds]
      Grab the real controller and expose a virtual "Microsoft X-Box 360 pad" (045e:028e) instead.
      Everything is passed through, except:
        A  = turbo while held (100 ms cycle = 10 presses/s)
        RB = toggle repeat (press once: RB repeats every 100 ms; press again: stops)
      The real controller is silent for every other program while grabbed.

Stop: press Pause on the G910 (or wait for the timeout). Grab released and virtual pad removed on exit.
Not handled in this spike: rumble (force feedback) forwarding.
"""
import glob
import os
import select
import subprocess
import sys
import time

import evdev
from evdev import UInput
from evdev import ecodes as e

from common import G910, evdev_nodes, hidraw_nodes

mode = sys.argv[1] if len(sys.argv) > 1 else 'probe'
seconds = int(sys.argv[2]) if len(sys.argv) > 2 else 180
VNAME = 'Microsoft X-Box 360 pad'
HALF = 0.05  # half of the 100 ms turbo cycle


def find_pad():
    for p in evdev.list_devices():
        d = evdev.InputDevice(p)
        caps = d.capabilities(absinfo=False)
        if e.BTN_SOUTH in caps.get(e.EV_KEY, []) and any(c == e.ABS_X for c in caps.get(e.EV_ABS, [])) \
                and d.info.vendor != 0x1209 and 'spike' not in d.name and d.name != VNAME:
            return d
        d.close()
    return None


def acl(path):
    out = subprocess.run(['getfacl', '-p', path], capture_output=True, text=True).stdout
    return 'user ACL rw' if f'user:{os.environ.get("USER", "")}:rw' in out else 'no user ACL'


def describe(d):
    sysdir = f'/sys/class/input/{os.path.basename(d.path)}/device'
    js = [os.path.basename(x) for x in glob.glob(f'{sysdir}/js*')]
    print(f'{d.path}: "{d.name}"  id={d.info.vendor:04x}:{d.info.product:04x} bus=0x{d.info.bustype:x} '
          f'ver=0x{d.info.version:x}  phys={d.phys!r}')
    print(f'   driver={os.path.basename(os.path.realpath(sysdir + "/device/driver")) if os.path.exists(sysdir + "/device/driver") else "?"}'
          f'  js={js or "none"}  perms={acl(d.path)}')
    print(f'   hidraw nodes for this VID:PID: {hidraw_nodes(d.info.vendor, d.info.product) or "none"}')
    # Never print the serial itself (AGENTS.md, Privacy): only whether it could identify a unit.
    u = (d.uniq or '').strip()
    kind = 'empty' if not u else 'placeholder' if not u.strip('0-:. ') else 'non-placeholder'
    print(f'   uniq: {kind}')
    caps = d.capabilities(verbose=True)
    for (tname, _), codes in caps.items():
        if tname in ('EV_SYN',):
            continue
        names = [c[0][0] if isinstance(c[0], tuple) else c[0] for c in codes] if tname == 'EV_ABS' else \
                [c[0] if isinstance(c, tuple) and isinstance(c[0], str) else (c[0][0] if isinstance(c[0], list) else c[0]) for c in codes]
        print(f'   {tname}: {" ".join(str(n) for n in names)}')
    if e.EV_ABS in d.capabilities():
        for code, ai in d.capabilities(absinfo=True)[e.EV_ABS]:
            print(f'      {e.ABS[code]:12s} min={ai.min} max={ai.max} flat={ai.flat} fuzz={ai.fuzz}')


def openers(paths):
    """{path: sorted process names} for our own processes that hold these device nodes open."""
    res = {p: set() for p in paths if p}
    for pid in os.listdir('/proc'):
        if not pid.isdigit():
            continue
        try:
            fds = os.listdir(f'/proc/{pid}/fd')
            comm = open(f'/proc/{pid}/comm').read().strip()
        except OSError:
            continue
        for fd in fds:
            try:
                tgt = os.readlink(f'/proc/{pid}/fd/{fd}')
            except OSError:
                continue
            if tgt in res:
                res[tgt].add(f'{comm}({pid})')
    return {k: sorted(v) for k, v in res.items()}


def kbd_node():
    k = [d for d in evdev_nodes(*G910) if d.phys.endswith('/input0')]
    return k[0] if k else None


pad = find_pad()
if not pad:
    sys.exit('No controller found. Is it switched on and paired with the adapter?')
describe(pad)
kbd = kbd_node()
t0 = time.time()

if mode == 'probe':
    print(f'\nRecording controller events for {seconds}s (no grab). Press buttons, move sticks; Pause to stop.')
    last_abs = {}
    fds = [pad.fd] + ([kbd.fd] if kbd else [])
    stop = False
    while not stop and time.time() - t0 < seconds:
        for fd in select.select(fds, [], [], 0.5)[0]:
            dev = pad if fd == pad.fd else kbd
            for ev in dev.read():
                if dev is kbd:
                    stop |= ev.type == e.EV_KEY and ev.code == e.KEY_PAUSE and ev.value == 0
                elif ev.type == e.EV_KEY:
                    n = e.BTN.get(ev.code, ev.code)
                    names = '/'.join(n) if isinstance(n, (list, tuple)) else str(n)
                    print(f'+{time.time() - t0:7.3f} 0x{ev.code:03x} {names} {"down" if ev.value else "up"}')
                elif ev.type == e.EV_ABS:
                    # print only big moves to keep the output readable
                    if abs(ev.value - last_abs.get(ev.code, 0)) > 4000 or ev.code in (e.ABS_HAT0X, e.ABS_HAT0Y):
                        last_abs[ev.code] = ev.value
                        print(f'+{time.time() - t0:7.3f} {e.ABS[ev.code]} = {ev.value}')
    sys.exit(0)

# ---------------- virtual mode ----------------
caps = pad.capabilities(absinfo=True)
caps = {t: c for t, c in caps.items() if t not in (e.EV_SYN, e.EV_FF)}
ui = UInput(caps, name=VNAME, vendor=0x045E, product=0x028E, version=0x110, bustype=e.BUS_USB)
time.sleep(0.5)
vpath = next((f'/dev/input/{os.path.basename(x)}' for x in glob.glob('/sys/class/input/event*')
              if open(f'{x}/device/name').read().strip() == VNAME), None)
print(f'\nvirtual pad: {vpath}  perms={acl(vpath) if vpath else "?"}  (games need user access to this node)')
pad.grab()
print(f'GRABBED real controller {pad.path}. A = turbo while held, RB = toggle repeat. Pause on the keyboard to stop.')

watch = [pad.path, vpath] + [f'/dev/input/{os.path.basename(x)}' for x in glob.glob('/sys/class/input/js*')]
last_open, next_scan = None, 0.0
a_held = rb_active = False
a_out = rb_out = 0
next_tick = None
stats = {'turbo_presses': 0}


def emit(code, val):
    ui.write(e.EV_KEY, code, val)
    ui.syn()


try:
    fds = [pad.fd] + ([kbd.fd] if kbd else [])
    stop = False
    while not stop and time.time() - t0 < seconds:
        timeout = max(0.0, next_tick - time.time()) if next_tick else 0.5
        for fd in select.select(fds, [], [], timeout)[0]:
            if kbd and fd == kbd.fd:
                for ev in kbd.read():
                    stop |= ev.type == e.EV_KEY and ev.code == e.KEY_PAUSE and ev.value == 0
                continue
            for ev in pad.read():
                if ev.type == e.EV_KEY and ev.code == e.BTN_SOUTH:          # A: turbo while held
                    if ev.value == 1 and not a_held:
                        a_held, a_out = True, 1
                        emit(e.BTN_SOUTH, 1); stats['turbo_presses'] += 1
                        next_tick = time.time() + HALF
                    elif ev.value == 0:
                        a_held = False
                        if a_out:
                            a_out = 0; emit(e.BTN_SOUTH, 0)
                elif ev.type == e.EV_KEY and ev.code == e.BTN_TR:           # RB: toggle repeat
                    if ev.value == 1:
                        rb_active = not rb_active
                        print(f'  RB repeat {"ON" if rb_active else "OFF"}')
                        if rb_active:
                            rb_out = 1; emit(e.BTN_TR, 1); stats['turbo_presses'] += 1
                            next_tick = time.time() + HALF
                        elif rb_out:
                            rb_out = 0; emit(e.BTN_TR, 0)
                elif ev.type != e.EV_SYN:
                    ui.write(ev.type, ev.code, ev.value)
                else:
                    ui.syn()
        if time.time() >= next_scan:
            now_open = openers(watch)
            if now_open != last_open:
                print(f'+{time.time() - t0:6.1f}s open by: ' + '; '.join(
                    f'{"REAL" if k == pad.path else "VIRTUAL" if k == vpath else k}={v or "-"}' for k, v in now_open.items()))
                last_open = now_open
            next_scan = time.time() + 3
        if next_tick and time.time() >= next_tick:
            if a_held:
                a_out ^= 1; emit(e.BTN_SOUTH, a_out); stats['turbo_presses'] += a_out
            if rb_active:
                rb_out ^= 1; emit(e.BTN_TR, rb_out); stats['turbo_presses'] += rb_out
            next_tick = time.time() + HALF if (a_held or rb_active) else None
finally:
    pad.ungrab()
    ui.close()
    print(f'grab released, virtual pad removed. Turbo presses emitted: {stats["turbo_presses"]}')
