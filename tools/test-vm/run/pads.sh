#!/bin/sh
# Prints the phys of every virtual pad the service made (input-configurator/pad/<n>), one per
# line, or "no virtual pad".
found=
for e in /sys/class/input/event*; do
  p=$(cat "$e/device/phys" 2>/dev/null)
  case "$p" in input-configurator/pad/*) echo "$p"; found=1 ;; esac
done
[ -n "$found" ] || echo "no virtual pad"
