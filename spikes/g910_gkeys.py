"""Spike (ROADMAP M2 step 1): what the G910's G-keys send in hardware mode, and across a mode change.

  python3 g910_gkeys.py scan [seconds]
      No state change, no grab. Prints MSC_SCAN and the key code of F1-F12 presses only (other keys
      are not printed), on both G910 nodes. Press F1-F9, then G1-G9, then Pause to stop.
  python3 g910_gkeys.py mode-change
      Timed prompts: hold G1 while the G-keys are unlocked (software mode), then while they are locked
      again (hardware mode). Prints the evdev F-key events, the held-key state and the HID++ G-key
      notifications around each change. Hardware mode is restored on every exit path.

Run it from a terminal, then click an empty area of the desktop, so the F-keys reach no application.
"""
import os
import select
import sys
import time

from evdev import ecodes as e

from common import G910, HidPP20, evdev_nodes, hidraw_nodes

F_KEYS = {getattr(e, f'KEY_F{i}'): f'F{i}' for i in range(1, 13)}
mode = sys.argv[1] if len(sys.argv) > 1 else 'scan'
t0 = time.time()


def ts():
    return f'+{time.time() - t0:7.3f}'


nodes = [d for d in evdev_nodes(*G910) if d.phys.rsplit('/', 1)[-1] in ('input0', 'input1')]
if not nodes:
    sys.exit('G910 evdev nodes not found')
role = {d.fd: d.phys.rsplit('/', 1)[-1] for d in nodes}
scan = {d.fd: None for d in nodes}


def read_evdev(timeout, stop_on_pause=False):
    """Print F-key events (with the MSC_SCAN of the same report) until timeout. True if Pause was released."""
    end = time.time() + timeout
    while True:  # at least one pass, so timeout=0 reads what is pending
        left = max(0.0, end - time.time())
        for fd in select.select([d.fd for d in nodes], [], [], left)[0]:
            dev = next(d for d in nodes if d.fd == fd)
            for ev in dev.read():
                if ev.type == e.EV_MSC and ev.code == e.MSC_SCAN:
                    scan[fd] = ev.value
                elif ev.type == e.EV_KEY:
                    if ev.code in F_KEYS:
                        v = {0: 'up', 1: 'down', 2: 'repeat'}[ev.value]
                        sc = f'0x{scan[fd]:x}' if scan[fd] is not None else 'none'
                        print(f'{ts()} evdev {role[fd]} {F_KEYS[ev.code]} {v}  MSC_SCAN={sc}')
                    if stop_on_pause and ev.code == e.KEY_PAUSE and ev.value == 0:
                        return True
                elif ev.type == e.EV_SYN:
                    scan[fd] = None
        if time.time() >= end:
            return False


def held_f_keys():
    return sorted(F_KEYS[k] for d in nodes for k in d.active_keys() if k in F_KEYS)


if mode == 'scan':
    seconds = int(sys.argv[2]) if len(sys.argv) > 2 else 120
    print(f'{seconds}s: press F1-F9, then G1-G9, then Pause to stop.')
    read_evdev(seconds, stop_on_pause=True)
    sys.exit(0)

if mode != 'mode-change':
    sys.exit(__doc__)

hid_path = [p for p, iface in hidraw_nodes(*G910) if iface == 1]
if not hid_path:
    sys.exit('G910 HID++ interface (USB interface 1) not found')
hid = HidPP20(hid_path[0])
gkey = hid.feature_index(0x8010)
if not gkey:
    sys.exit('GKEY feature (0x8010) not found')


def hidpp(data):
    """HID++ packets only (report ids 0x10 and 0x11); keyboard reports are never printed."""
    return len(data) >= 4 and data[0] in (0x10, 0x11)


def set_software_mode(on):
    """GKEY fn 2. Logs every HID++ packet until the reply (2 s at most), and carries on without one."""
    name = 'UNLOCK (software mode)' if on else 'LOCK (hardware mode)'
    swid = (2 << 4) | HidPP20.SWID
    msg = bytes([0x11, 0xFF, gkey, swid, 1 if on else 0])
    print(f'{ts()} >>> {name}: sent {msg.hex(" ")}')
    os.write(hid.fd, msg.ljust(20, b'\0'))
    end = time.time() + 2
    while (left := end - time.time()) > 0:
        if not select.select([hid.fd], [], [], left)[0]:
            break
        data = os.read(hid.fd, 64)
        if not hidpp(data):
            continue
        print(f'{ts()}     hid++ {data[:8].hex(" ")}')
        if data[2] == gkey and data[3] == swid:
            print(f'{ts()} >>> {name}: replied')
            return
        if data[2] in (0xFF, 0x8F) and data[3] == gkey:
            print(f'{ts()} >>> {name}: ERROR reply')
            return
    print(f'{ts()} >>> {name}: NO REPLY within 2 s')


def watch(seconds):
    """Print evdev F-key events and HID++ G-key notifications for a while."""
    end = time.time() + seconds
    fds = [d.fd for d in nodes] + [hid.fd]
    while (left := end - time.time()) > 0:
        ready = select.select(fds, [], [], left)[0]
        if hid.fd in ready:
            data = os.read(hid.fd, 64)
            if len(data) >= 6 and data[0] == 0x11 and data[2] == gkey and data[3] & 0x0F == 0:
                mask = data[4] | (data[5] << 8)
                down = [f'G{i + 1}' for i in range(9) if mask & (1 << i)]
                print(f'{ts()} hid++ G-keys held: {down or "none"}')
            elif hidpp(data):
                print(f'{ts()} hid++ other {data[:8].hex(" ")}')
        if any(fd != hid.fd for fd in ready):
            read_evdev(0)


def phase(prompt, seconds):
    print(f'\n{ts()} {prompt}')
    watch(seconds)


try:
    set_software_mode(False)
    phase('A. Hardware mode. HOLD G1 now and keep holding it.', 4)
    print(f'{ts()} F-keys held on evdev before the change: {held_f_keys() or "none"}')
    set_software_mode(True)
    phase('   (keep holding G1)', 3)
    print(f'{ts()} F-keys held on evdev after the change: {held_f_keys() or "none"}')
    phase('   RELEASE G1 now.', 4)
    phase('B. Software mode. HOLD G1 now and keep holding it.', 4)
    set_software_mode(False)
    phase('   (keep holding G1)', 3)
    print(f'{ts()} F-keys held on evdev after the change: {held_f_keys() or "none"}')
    phase('   RELEASE G1 now.', 4)
    print(f'{ts()} F-keys held on evdev at the end: {held_f_keys() or "none"}')
    print(f'\n{ts()} Done.')
finally:
    try:
        set_software_mode(False)
    finally:
        hid.close()
