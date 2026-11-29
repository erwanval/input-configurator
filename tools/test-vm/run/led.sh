#!/bin/sh
# Prints the brightness of one LED (capslock, numlock, scrolllock) of the input device whose
# phys is $1, e.g. `led.sh ic-sim/1-3/input0 capslock`.
for d in /sys/class/input/input*; do
  if [ "$(cat "$d/phys" 2>/dev/null)" = "$1" ]; then
    cat "$d"/input*::"$2"/brightness
    exit 0
  fi
done
echo "no input device with phys $1" >&2
exit 1
