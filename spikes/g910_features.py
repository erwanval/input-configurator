"""Spike: list the G910's HID++ 2.0 features (read-only queries, changes nothing)."""
import sys

from common import G910, HidPP20, hidraw_nodes

nodes = [p for p, iface in hidraw_nodes(*G910) if iface == 1]
if not nodes:
    sys.exit('G910 HID++ interface (USB interface 1) not found')
dev = HidPP20(nodes[0])
try:
    proto = dev.request(0x00, 1)
    print(f'{nodes[0]}: HID++ protocol {proto[0]}.{proto[1]}')
    for idx, fid, ver in dev.list_features():
        print(f'  index {idx:2d}  feature 0x{fid:04X}  v{ver}  {HidPP20.FEATURE_NAMES.get(fid, "")}')
finally:
    dev.close()
