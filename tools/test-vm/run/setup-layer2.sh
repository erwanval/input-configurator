#!/bin/sh
# Root step of test layer 2 (ADR 0012), run through pkexec by `cargo xtask test 2`: installs
# 61-ic-test-sim.rules, loads uinput and uhid (modules some VMs don't load at boot, e.g.
# Nobara) and applies the rule to them; installs the controller helper's test build (simulated
# pads) with its socket and service units, as the root step of first run will (SPEC §6.3).
# Test VMs only.
set -eu
here=$(dirname "$0")
rule=/etc/udev/rules.d/61-ic-test-sim.rules
install -m 644 "$here/61-ic-test-sim.rules" "$rule"
if command -v restorecon >/dev/null; then restorecon "$rule"; fi
udevadm control --reload
modprobe uinput
modprobe uhid
udevadm trigger --action=change /sys/devices/virtual/misc/uinput /sys/devices/virtual/misc/uhid
udevadm settle

helper=/usr/local/libexec/input-configurator/input-configurator-helper
install -D -m 755 "$here/../bin/input-configurator-helper-sim" "$helper"
install -m 644 "$here/../systemd/input-configurator-helper.socket" /etc/systemd/system/
sed "s|@HELPER@|$helper|g" "$here/../systemd/input-configurator-helper.service" \
    > /etc/systemd/system/input-configurator-helper.service
chmod 644 /etc/systemd/system/input-configurator-helper.service
if command -v restorecon >/dev/null; then
    restorecon -R /usr/local/libexec/input-configurator /etc/systemd/system/input-configurator-helper.*
fi
systemctl daemon-reload
systemctl enable --now input-configurator-helper.socket
