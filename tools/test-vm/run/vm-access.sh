#!/bin/sh
# Gives the test user access to the VM's own input event nodes (QEMU's keyboard, mouse and
# tablet: not simulated devices, which have their own rule), or takes it back: `grant` or
# `revoke`. Without the app's udev rule the service reports them "no access", which puts the
# tray in its error state (SPEC §7.10). Root through the harness polkit rule.
set -e
user=$(id -un)
for d in /sys/class/input/input*; do
  case "$(cat "$d/phys" 2>/dev/null)" in ic-sim/* | "") continue ;; esac
  case "$(readlink -f "$d")" in /sys/devices/virtual/*) continue ;; esac
  for n in "$d"/event*; do
    [ -e "$n" ] || continue
    node="/dev/input/$(basename "$n")"
    case "$1" in
      grant) pkexec /usr/bin/setfacl -m "u:$user:rw" "$node" < /dev/null ;;
      revoke) pkexec /usr/bin/setfacl -x "u:$user" "$node" < /dev/null ;;
      *) echo "usage: vm-access.sh grant|revoke" >&2; exit 2 ;;
    esac
    echo "$1 $node"
  done
done
