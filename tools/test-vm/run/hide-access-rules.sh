#!/bin/sh
# Hides other packages' device access rules for this run (ADR 0012, 2026-11-28 amendment), so a
# test sees systemd's own rules and the app's rule only. Run as root, in a test VM only: the
# snapshot revert undoes it.
#
# A rule file is hidden when systemd doesn't ship it and it sets access (uaccess, MODE, GROUP,
# OWNER or setfacl). Hiding = an empty file of the same name in /etc/udev/rules.d, which
# overrides /usr/lib/udev/rules.d (a file already in /etc is emptied). Prints each file hidden.
# Only input, hidraw and misc (uinput) devices are re-triggered: the other hidden files (printers,
# DRM…) don't change devices already set up.
set -eu
etc=/etc/udev/rules.d
for f in /usr/lib/udev/rules.d/*.rules "$etc"/*.rules; do
  [ -s "$f" ] || continue
  name=$(basename "$f")
  case $name in 70-input-configurator.rules) continue ;; esac
  # A file in /etc shadows the one in /usr/lib: only the one in effect counts.
  [ "$f" != "$etc/$name" ] && [ -e "$etc/$name" ] && continue
  grep -qE 'uaccess|MODE=|GROUP=|OWNER=|setfacl' "$f" || continue
  # Several packages can own one file (32- and 64-bit); unowned files give no name.
  pkg=$(rpm -qf --qf '%{NAME}\n' "$f" 2>/dev/null) || pkg=
  pkg=$(echo "$pkg" | head -n 1)
  case $pkg in systemd | systemd-udev) continue ;; esac
  : > "$etc/$name"
  echo "hidden: $f (${pkg:-no package})"
done
udevadm control --reload
udevadm trigger --action=change --subsystem-match=input --subsystem-match=hidraw \
  --subsystem-match=misc
udevadm settle
