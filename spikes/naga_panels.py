"""Spike: what happens when the Naga Trinity side panel is swapped (2 / 7 / 12 buttons)?

Read-only: no grab, nothing written to the mouse. Listens to every Naga evdev node and every
Naga hidraw node, and prints anything that isn't plain mouse motion:
  - evdev key/button events and the rarely used ABS_MISC / ABS_VOLUME / HWHEEL axes
  - hidraw iface 0: only when the button byte (0, incl. the 3 padding bits the kernel ignores) changes
  - hidraw iface 1 and 2: every report (iface 1 carries Razer report IDs 1-5)

Stop: press Pause on the keyboard (or timeout). Usage: python3 naga_panels.py [seconds]
"""
import os
import select
import sys
import time

from evdev import ecodes as e

from common import G910, NAGA, evdev_nodes, hidraw_nodes

seconds = int(sys.argv[1]) if len(sys.argv) > 1 else 600
t0 = time.time()
os.makedirs(os.path.join(os.path.dirname(__file__), 'logs'), exist_ok=True)
log = open(os.path.join(os.path.dirname(__file__), 'logs', time.strftime('panels-%Y%m%d-%H%M%S.log')), 'w', buffering=1)


def out(msg):
    line = f'+{time.time() - t0:7.3f}  {msg}'
    print(line, flush=True)
    log.write(line + '\n')


nodes = evdev_nodes(*NAGA)
kbd = next((d for d in evdev_nodes(*G910) if d.phys.endswith('/input0')), None)
raws = [(os.open(p, os.O_RDONLY | os.O_NONBLOCK), p, i) for p, i in hidraw_nodes(*NAGA)]
for d in nodes:
    out(f'evdev  {d.path} "{d.name}" {d.phys}')
for _, p, i in raws:
    out(f'hidraw {p} iface {i}')

by_fd = {d.fd: d for d in nodes}
raw_by_fd = {fd: (p, i) for fd, p, i in raws}
last_btn = None
fds = list(by_fd) + list(raw_by_fd) + ([kbd.fd] if kbd else [])
stop = False
try:
    while not stop and time.time() - t0 < seconds:
        for fd in select.select(fds, [], [], 0.5)[0]:
            if kbd and fd == kbd.fd:
                for ev in kbd.read():
                    stop |= ev.type == e.EV_KEY and ev.code == e.KEY_PAUSE and ev.value == 0
            elif fd in raw_by_fd:
                p, i = raw_by_fd[fd]
                data = os.read(fd, 128)
                if i == 0:
                    if data[0] != last_btn:
                        last_btn = data[0]
                        out(f'{os.path.basename(p):9s} iface0 button byte -> {data[0]:08b}   (report {data.hex(" ")})')
                else:
                    out(f'{os.path.basename(p):9s} iface{i} report {data.hex(" ")}')
            else:
                d = by_fd[fd]
                for ev in d.read():
                    if ev.type == e.EV_KEY and ev.value in (0, 1):
                        n = e.BTN.get(ev.code) or e.KEY.get(ev.code) or ev.code
                        n = n[0] if isinstance(n, (list, tuple)) else n
                        out(f'{os.path.basename(d.path):9s} {n} {"down" if ev.value else "up"}')
                    elif ev.type == e.EV_MSC and d.phys.endswith('/input0'):
                        out(f'{os.path.basename(d.path):9s} MSC_SCAN {ev.value:#x}')
                    elif ev.type == e.EV_ABS:
                        out(f'{os.path.basename(d.path):9s} {e.ABS.get(ev.code, ev.code)} = {ev.value}')
                    elif ev.type == e.EV_REL and ev.code in (e.REL_HWHEEL, e.REL_HWHEEL_HI_RES):
                        out(f'{os.path.basename(d.path):9s} {e.REL[ev.code]} {ev.value:+d}')
finally:
    for fd, _, _ in raws:
        os.close(fd)
    out('stopped')
