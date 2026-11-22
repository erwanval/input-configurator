"""Spike: grab ONLY the Naga side-panel node, remap two buttons, pass the rest through, measure latency.

- Side button 1 -> Volume up, side button 2 -> Volume down (visible on KDE, harmless).
- Side buttons 3..12 pass through unchanged (type 3 ... = as usual).
- The G910 and the Naga's other nodes are NOT grabbed: your keyboard's "1" is unaffected.
- Latency = time when the remapped event has been written to uinput minus the kernel timestamp
  of the original event (both CLOCK_REALTIME). Reading our own virtual device back isn't possible
  as a normal user: uinput-created nodes are root:input without a user ACL.

Stop: press Pause on the keyboard, or wait for the timeout (default 90 s). The grab is released on exit
(the kernel also releases it automatically if this process dies).
"""
import os
import select
import statistics
import sys
import time

import evdev
from evdev import UInput
from evdev import ecodes as e

from common import G910, NAGA, evdev_nodes

seconds = int(sys.argv[1]) if len(sys.argv) > 1 else 90
REMAP = {e.KEY_1: e.KEY_VOLUMEUP, e.KEY_2: e.KEY_VOLUMEDOWN}

side = [d for d in evdev_nodes(*NAGA) if d.phys.endswith('/input2')]
kbd = [d for d in evdev_nodes(*G910) if d.phys.endswith('/input0')]
if not side:
    sys.exit('Naga side-panel node (USB interface 2) not found')
side, kbd = side[0], kbd[0] if kbd else None
main = [d for d in evdev_nodes(*NAGA) if d.phys.endswith('/input0')]  # observed only, never grabbed
main = main[0] if main else None
print(f'side panel: {side.path} "{side.name}" {side.phys}')

keys = set(side.capabilities().get(e.EV_KEY, [])) | set(REMAP.values())
ui = UInput({e.EV_KEY: sorted(keys)}, name='input-configurator-spike-kbd', vendor=0x1209, product=0x0002)
lat = []
t0 = time.time()
side.grab()
print(f'GRABBED {side.path}. Press side buttons 1, 2 (volume), then 3..12, then Pause on the keyboard.')
try:
    fds = [side.fd] + ([kbd.fd] if kbd else []) + ([main.fd] if main else [])
    stop = False
    while not stop and time.time() - t0 < seconds:
        r, _, _ = select.select(fds, [], [], 0.5)
        for fd in r:
            if fd == side.fd:
                for ev in side.read():
                    if ev.type == e.EV_KEY:
                        out = REMAP.get(ev.code, ev.code)
                        ui.write(e.EV_KEY, out, ev.value)
                        ui.syn()
                        lat.append((time.time() - ev.timestamp()) * 1e6)
                        if ev.value == 1:
                            print(f'  side {e.KEY[ev.code]:10s} -> {e.KEY[out]}')
            elif kbd and fd == kbd.fd:
                for ev in kbd.read():
                    if ev.type == e.EV_KEY and ev.code == e.KEY_PAUSE and ev.value == 0:
                        stop = True
                    elif ev.type == e.EV_KEY and ev.code == e.KEY_1 and ev.value == 1:
                        print('  G910 KEY_1 pressed: still delivered normally (keyboard not grabbed)')
            elif main and fd == main.fd:
                for ev in main.read():
                    if ev.type == e.EV_KEY and ev.value == 1:
                        n = e.BTN.get(ev.code, ev.code)
                        print(f'  Naga main node: {n[0] if isinstance(n, (list, tuple)) else n} (not grabbed)')
finally:
    side.ungrab()
    ui.close()
    print('grab released, virtual device removed')
    if lat:
        lat.sort()
        print(f'latency over {len(lat)} events: median {statistics.median(lat):.0f} µs, '
              f'p95 {lat[int(len(lat) * 0.95) - 1]:.0f} µs, max {lat[-1]:.0f} µs')
