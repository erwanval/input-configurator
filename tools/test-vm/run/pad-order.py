#!/usr/bin/python3 -I
# The controllers an SDL game sees, in SDL's order (index order, which games use for player
# numbers), through the system's SDL3 (ROADMAP M2 step 7: player order). Test VMs only.
#   pad-order.py list           a game started now: the list once
#   pad-order.py watch <secs>   a game already running: the list each time it changes
# One line per list: `order: <phys> | <phys> …`, each pad named by its input device's phys
# (`input-configurator/pad/1` is the service's virtual pad 1, `ic-sim/…` a simulated pad).
import ctypes
import os
import sys
import time

SDL_INIT_JOYSTICK = 0x200
sdl = ctypes.CDLL("libSDL3.so.0")
sdl.SDL_GetJoysticks.restype = ctypes.POINTER(ctypes.c_uint32)
sdl.SDL_GetJoysticks.argtypes = [ctypes.POINTER(ctypes.c_int)]
sdl.SDL_GetJoystickPathForID.restype = ctypes.c_char_p
sdl.SDL_GetJoystickPathForID.argtypes = [ctypes.c_uint32]
sdl.SDL_GetError.restype = ctypes.c_char_p


def phys(path):
    node = os.path.basename(path or "")
    try:
        with open(f"/sys/class/input/{node}/device/phys") as f:
            return f.read().strip() or node
    except OSError:
        return node or "?"


def order():
    n = ctypes.c_int(0)
    ids = sdl.SDL_GetJoysticks(ctypes.byref(n))
    names = [phys((sdl.SDL_GetJoystickPathForID(ids[i]) or b"").decode()) for i in range(n.value)]
    sdl.SDL_free(ids)
    return "order: " + " | ".join(names)


if not sdl.SDL_Init(SDL_INIT_JOYSTICK):
    sys.exit(f"SDL_Init: {sdl.SDL_GetError().decode()}")
if sys.argv[1:2] == ["list"]:
    print(order(), flush=True)
elif sys.argv[1:2] == ["watch"]:
    end = time.monotonic() + float(sys.argv[2])
    last = None
    while time.monotonic() < end:
        sdl.SDL_PumpEvents()
        now = order()
        if now != last:
            print(now, flush=True)
            last = now
        time.sleep(0.05)
else:
    sys.exit("usage: pad-order.py list | watch <secs>")
sdl.SDL_Quit()
