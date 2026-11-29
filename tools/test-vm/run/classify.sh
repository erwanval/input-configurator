#!/bin/sh
# How udev and KWin classify the input device whose phys is $1 (ROADMAP M1: how KDE classifies
# the service's virtual devices). Prints its udev ID_INPUT* properties, then KWin's view of it
# (org.kde.KWin.InputDevice properties), one `name=value` per line.
for d in /sys/class/input/input*; do
  [ "$(cat "$d/phys" 2>/dev/null)" = "$1" ] || continue
  node=$(basename "$d"/event*)
  echo "node=$node"
  udevadm info -q property -n "/dev/input/$node" | grep '^ID_INPUT' | sort
  for p in name keyboard alphaNumericKeyboard pointer touchpad tabletTool tabletPad touch \
           switchDevice gestureSupport; do
    v=$(busctl --user get-property org.kde.KWin "/org/kde/KWin/InputDevice/$node" \
        org.kde.KWin.InputDevice "$p" 2>&1)
    echo "kwin.$p=$v"
  done
  exit 0
done
echo "no input device with phys $1" >&2
exit 1
