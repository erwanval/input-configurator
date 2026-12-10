#!/bin/sh
# Takes the test user's access away from the event nodes of the input devices whose phys starts
# with $1 (their ACL is cleared, as without the app's udev rule), for a scenario that checks the
# "no access" status. Root through the harness polkit rule; the device goes with the scenario.
found=
for d in /sys/class/input/input*; do
  case "$(cat "$d/phys" 2>/dev/null)" in "$1"*) ;; *) continue ;; esac
  for n in "$d"/event*; do
    [ -e "$n" ] || continue
    pkexec /usr/bin/setfacl -b "/dev/input/$(basename "$n")" < /dev/null || exit 1
    found=1
  done
done
[ -n "$found" ] || { echo "no input device with phys $1*" >&2; exit 1; }
echo "access removed"
