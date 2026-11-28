#!/bin/sh
# Test layer 5, the harness itself (ADR 0012): run by `cargo xtask test 5` as the test user over
# SSH, from the folder the runner copied (bin, run, system-tests…).
set -eu
cd "$(dirname "$0")/.."
user=$(id -un)
fail() { echo "FAIL: $*"; exit 1; }

[ "$(pkexec --disable-internal-agent id -u </dev/null)" = 0 ] ||
  fail "pkexec didn't run as root without a prompt (the polkit rule)"
echo "ok: pkexec runs over SSH without a prompt"

session=$(loginctl show-seat seat0 -p ActiveSession --value)
[ -n "$session" ] && [ "$(loginctl show-session "$session" -p Name --value)" = "$user" ] ||
  fail "seat0's active session isn't $user's (autologin)"
echo "ok: $user owns seat0's active session"

# /dev/uinput's ACL, recomputed from the rules in effect: strip it, then a change event.
uinput_acl() {
  pkexec sh -c 'modprobe uinput && setfacl -b /dev/uinput &&
    udevadm trigger --action=change /sys/devices/virtual/misc/uinput && udevadm settle' </dev/null
  getfacl -p /dev/uinput 2>/dev/null | grep -q "^user:$user:"
}
if uinput_acl; then before=yes; else before=no; fi
pkexec sh "$PWD/run/hide-access-rules.sh" </dev/null
if uinput_acl; then
  fail "/dev/uinput still gives $user access once other packages' rules are hidden"
fi
if [ $before = yes ]; then
  echo "ok: other packages' rules gave $user /dev/uinput; hidden, they no longer do"
else
  echo "ok: no rule gives $user /dev/uinput here, before or after hiding (nothing to hide for it)"
fi
