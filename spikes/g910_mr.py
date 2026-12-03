"""Spike (ROADMAP M3 step 6): does the G910 report M1-M3 and MR over HID++ in hardware mode?

  python3 g910_mr.py [seconds]

Read-only: no write to the keyboard, no grab. Listens on the G910's HID++ node (USB interface 1)
and prints only M-key (feature index 9) and MR (index 10) reports, nothing else. Run it while the
service is stopped (the keyboard is then in hardware mode), press MR and M1 a few times.
"""
import os
import select
import sys
import time

from common import G910, hidraw_nodes

MKEYS, MR = 9, 10

seconds = int(sys.argv[1]) if len(sys.argv) > 1 else 20
paths = [p for p, iface in hidraw_nodes(*G910) if iface == 1]
if not paths:
    sys.exit('no G910 HID++ node (USB interface 1)')
fd = os.open(paths[0], os.O_RDONLY | os.O_NONBLOCK)
print(f'listening on {paths[0]} for {seconds} s: press MR, then M1, a few times')
seen = 0
end = time.time() + seconds
try:
    while time.time() < end:
        ready, _, _ = select.select([fd], [], [], 0.5)
        if not ready:
            continue
        try:
            data = os.read(fd, 64)
        except BlockingIOError:
            continue
        if len(data) >= 5 and data[0] in (0x11, 0x12) and data[2] in (MKEYS, MR):
            seen += 1
            name = 'MR' if data[2] == MR else 'M-keys'
            print(f'{name} report: {data[:6].hex(" ")}')
finally:
    os.close(fd)
print(f'done: {seen} M-key/MR reports')
