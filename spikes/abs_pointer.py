"""Spike: absolute cursor positioning on KDE Wayland through a uinput absolute-pointer device.

Moves the cursor to a few points (no clicks), reads back the real position via KWin,
then restores the original position. The virtual device is destroyed on exit.
Usage: python3 abs_pointer.py [layout_width layout_height]
"""
import sys
import time

from evdev import AbsInfo, UInput
from evdev import ecodes as e

from kwin_cursor import cursor_pos

W, H = (int(sys.argv[1]), int(sys.argv[2])) if len(sys.argv) > 2 else (3840, 1080)
caps = {
    e.EV_KEY: [e.BTN_LEFT, e.BTN_RIGHT, e.BTN_MIDDLE],
    e.EV_ABS: [(e.ABS_X, AbsInfo(0, 0, W - 1, 0, 0, 0)), (e.ABS_Y, AbsInfo(0, 0, H - 1, 0, 0, 0))],
}


def move(ui, x, y):
    ui.write(e.EV_ABS, e.ABS_X, x)
    ui.write(e.EV_ABS, e.ABS_Y, y)
    ui.syn()


orig = cursor_pos()
print(f'original cursor: {orig}   (assumed layout {W}x{H})')
targets = [(100, 100), (1900, 540), (1940, 540), (3800, 1000), (960, 540)]
with UInput(caps, name='input-configurator-spike-abs', vendor=0x1209, product=0x0001) as ui:
    time.sleep(1.0)  # let libinput/KWin pick up the new device
    results = []
    for x, y in targets:
        move(ui, x, y)
        time.sleep(0.2)
        got = cursor_pos()
        err = ((got[0] - x) ** 2 + (got[1] - y) ** 2) ** 0.5
        results.append(err)
        print(f'  asked ({x:4d},{y:4d}) -> got ({got[0]:7.1f},{got[1]:7.1f})  error {err:6.1f} px')
    move(ui, int(orig[0]), int(orig[1]))
    time.sleep(0.2)
print('restored cursor:', cursor_pos())
print('RESULT:', 'OK (max error %.1f px)' % max(results) if max(results) < 3 else 'MISMATCH (max error %.1f px)' % max(results))
