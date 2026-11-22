"""Spike: record what every Naga Trinity / G910 node emits, with G910 G-keys unlocked.

Read-only on evdev (no grab: keys keep working normally while it runs).
On the G910 it sends the HID++ "GKEY software mode" command (feature 0x8010, fn 2) so G-keys
stop sending F1-F9 and report on the HID++ channel instead; this is undone on exit
(and resets anyway when the keyboard is replugged).

Stop: press Pause (or wait for the timeout). Log: spikes/logs/probe-<time>.log
Usage: python3 probe.py [--no-divert] [--seconds N]
"""
import os
import select
import sys
import time
from collections import defaultdict

from evdev import ecodes as e

from common import G910, NAGA, HidPP20, evdev_nodes, hidraw_nodes

divert = '--no-divert' not in sys.argv
seconds = int(sys.argv[sys.argv.index('--seconds') + 1]) if '--seconds' in sys.argv else 600
os.makedirs(os.path.join(os.path.dirname(__file__), 'logs'), exist_ok=True)
logpath = os.path.join(os.path.dirname(__file__), 'logs', time.strftime('probe-%Y%m%d-%H%M%S.log'))
log = open(logpath, 'w', buffering=1)
t0 = time.time()


def out(msg):
    line = f'+{time.time() - t0:7.3f}  {msg}'
    print(line, flush=True)
    log.write(line + '\n')


nodes = evdev_nodes(*NAGA) + evdev_nodes(*G910)
by_fd = {d.fd: d for d in nodes}
for d in nodes:
    out(f'listening {d.path}  "{d.name}"  phys={d.phys}')

hidpp = None
feat = {}
gk = [p for p, iface in hidraw_nodes(*G910) if iface == 1]
if gk:
    hidpp = HidPP20(gk[0])
    feat = {name: hidpp.feature_index(fid) for name, fid in (('GKEY', 0x8010), ('MKEYS', 0x8020), ('MR', 0x8030))}
    out(f'G910 HID++ on {gk[0]}: feature indexes {feat}')
    if divert:
        hidpp.request(feat['GKEY'], 2, b'\x01')
        out('G-keys switched to software mode (no more F1-F9)')

seen = defaultdict(set)
rel_counts = defaultdict(int)
prev_bits = {}
SKIP_REL = {e.REL_X, e.REL_Y, e.REL_WHEEL_HI_RES, e.REL_HWHEEL_HI_RES}


def decode_hidpp(data):
    idx = data[2]
    names = {v: k for k, v in feat.items()}
    if idx not in names:
        return f'other HID++ report: {data[:8].hex(" ")}'
    name = names[idx]
    if name == 'GKEY':
        bits, labels = int.from_bytes(data[4:6], 'little'), [f'G{i + 1}' for i in range(16)]
    elif name == 'MKEYS':
        bits, labels = data[4], ['M1', 'M2', 'M3', 'M4']
    else:
        bits, labels = data[4], ['MR']
    old = prev_bits.get(name, 0)
    prev_bits[name] = bits
    changes = [f'{labels[i]} {"down" if bits >> i & 1 else "up"}' for i in range(len(labels)) if (bits ^ old) >> i & 1]
    for c in changes:
        seen[f'HID++ {name}'].add(c.split()[0])
    return f'HID++ {name}: {", ".join(changes) or "no change"}   raw={data[:8].hex(" ")}'


stop = False
try:
    fds = list(by_fd) + ([hidpp.fd] if hidpp else [])
    while not stop and time.time() - t0 < seconds:
        r, _, _ = select.select(fds, [], [], 0.5)
        for fd in r:
            if hidpp and fd == hidpp.fd:
                data = os.read(fd, 64)
                if data and data[0] in (0x10, 0x11):
                    out(f'{os.path.basename(gk[0]):9s} {decode_hidpp(data)}')
                continue
            d = by_fd[fd]
            scan = None
            for ev in d.read():
                if ev.type == e.EV_MSC and ev.code == e.MSC_SCAN:
                    scan = ev.value
                elif ev.type == e.EV_KEY and ev.value in (0, 1):
                    name = e.BTN.get(ev.code) or e.KEY.get(ev.code) or ev.code
                    name = name[0] if isinstance(name, (list, tuple)) else name
                    seen[f'{d.path} "{d.name}"'].add(name)
                    out(f'{os.path.basename(d.path):9s} {name:16s} {"down" if ev.value else "up  "}'
                        f'  scan={hex(scan) if scan is not None else "-"}')
                    scan = None
                    if ev.code == e.KEY_PAUSE and ev.value == 0:
                        stop = True
                elif ev.type == e.EV_REL:
                    rel_counts[(d.path, ev.code)] += 1
                    if ev.code not in SKIP_REL:
                        out(f'{os.path.basename(d.path):9s} {e.REL[ev.code]} {ev.value:+d}')
finally:
    if hidpp and divert:
        try:
            hidpp.request(feat['GKEY'], 2, b'\x00')
            out('G-keys back to hardware mode')
        except Exception as ex:  # keyboard unplugged etc.
            out(f'could not restore G-key mode: {ex}')
    out('===== summary =====')
    for k, v in seen.items():
        out(f'{k}: {" ".join(sorted(map(str, v)))}')
    for (path, code), n in rel_counts.items():
        out(f'{path}: {e.REL[code]} x{n}')
    out(f'log: {logpath}')
