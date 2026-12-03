#!/bin/sh
# Sets the display scale of the VM's first enabled screen to $1 (e.g. 1.5) with kscreen-doctor,
# and prints that screen's name, mode and scale (ROADMAP M3: absolute positions at scales other
# than 100 %). KScreen talks to KWin over Wayland: the session's display is needed.
# Over SSH neither is set; the session's socket is wayland-0 or wayland-1 depending on the distro.
if [ -z "$WAYLAND_DISPLAY" ]; then
  for w in "$XDG_RUNTIME_DIR"/wayland-[0-9]; do [ -S "$w" ] && WAYLAND_DISPLAY=$(basename "$w") && break; done
fi
export WAYLAND_DISPLAY
export DBUS_SESSION_BUS_ADDRESS="${DBUS_SESSION_BUS_ADDRESS:-unix:path=$XDG_RUNTIME_DIR/bus}"
name=$(kscreen-doctor -j | python3 -I -c '
import json, sys
outputs = [o for o in json.load(sys.stdin)["outputs"] if o.get("enabled")]
print(outputs[0]["name"])')
[ -n "$name" ] || { echo "no enabled screen" >&2; exit 1; }
kscreen-doctor "output.$name.scale.$1" >/dev/null || exit 1
sleep 1
kscreen-doctor -j | python3 -I -c '
import json, sys
for o in json.load(sys.stdin)["outputs"]:
    if o["name"] == sys.argv[1]:
        print(o["name"], o.get("currentModeId"), "scale", o.get("scale"))' "$name"
