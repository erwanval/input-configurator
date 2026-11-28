#!/bin/sh
# Root step of test layer 2 (ADR 0012), run through pkexec by `cargo xtask test 2`: installs
# 61-ic-test-sim.rules, loads uinput (a module some VMs don't load at boot, e.g. Nobara) and
# applies the rule to it. Test VMs only.
set -eu
rule=/etc/udev/rules.d/61-ic-test-sim.rules
install -m 644 "$(dirname "$0")/61-ic-test-sim.rules" "$rule"
if command -v restorecon >/dev/null; then restorecon "$rule"; fi
udevadm control --reload
modprobe uinput
udevadm trigger --action=change /sys/devices/virtual/misc/uinput
udevadm settle
