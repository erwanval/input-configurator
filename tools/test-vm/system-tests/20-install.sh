#!/bin/sh
# Test layer 5 (ADR 0012): first run, an update, a rollback, a tampered release and the
# uninstall (SPEC §6.3), with the app's own command-line flows and the test releases in the
# release mock. Build them first: `cargo xtask release-test 0.1.0`, `… 0.2.0`, `… 0.3.0 --broken`.
# Run by `cargo xtask test 5` as the test user over SSH, after 00-harness.sh hid other packages'
# access rules, so access comes from the app's own rule.
set -eu
cd "$(dirname "$0")/.."
here=$PWD
user=$(id -un)
fail() { echo "FAIL: $*"; exit 1; }
mock=$here/release-mock
for v in 0.1.0 0.2.0 0.3.0; do
  [ -f "$mock/releases/v$v.json" ] ||
    fail "no test release $v in the mock: cargo xtask release-test 0.1.0, 0.2.0, then 0.3.0 --broken"
done

python3 -m http.server -d "$mock" --bind 127.0.0.1 8765 >/dev/null 2>&1 &
server=$!
dl=$(mktemp -d)
trap 'kill $server 2>/dev/null; rm -rf "$dl"' EXIT
latest() {
  mkdir -p "$mock/repos/test/releases"
  cp "$mock/releases/v$1.json" "$mock/repos/test/releases/latest"
}
latest 0.1.0
i=0
until curl -sf -o /dev/null http://127.0.0.1:8765/repos/test/releases/latest; do
  i=$((i + 1)); [ $i -lt 50 ] || fail "the release mock didn't start"; sleep 0.2
done

data=${XDG_DATA_HOME:-$HOME/.local/share}/input-configurator
unit=${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/input-configurator.service
helper=/usr/local/libexec/input-configurator/input-configurator-helper
rule=/etc/udev/rules.d/70-input-configurator.rules
current() { basename "$(readlink "$data/current" 2>/dev/null || echo none)"; }
# The running service answers this version's CLI (the hello must match).
answers() { "$data/current/input-configurator-service" status >/dev/null 2>&1; }
uinput_access() { getfacl -p /dev/uinput 2>/dev/null | grep -q "^user:$user:"; }

# --- First run, from the extracted download ------------------------------------------------
tar xzf "$mock/download/v0.1.0/input-configurator-0.1.0.tar.gz" -C "$dl"
"$dl/input-configurator-0.1.0/input-configurator" --install || fail "first run failed"
[ "$(current)" = 0.1.0 ] || fail "current is $(current), not 0.1.0"
systemctl --user is-enabled -q input-configurator.service || fail "the user unit isn't enabled"
systemctl --user is-active -q input-configurator.service || fail "the service isn't running"
answers || fail "the service doesn't answer"
grep -q "^ExecStart=$data/current/input-configurator-service" "$unit" ||
  fail "the unit doesn't run current's service"
[ -f "${XDG_DATA_HOME:-$HOME/.local/share}/applications/input-configurator.desktop" ] ||
  fail "no menu entry"
[ -x "$helper" ] && [ -f "$rule" ] || fail "the root step didn't install the helper and the rule"
[ "$(stat -c %U "$helper")" = root ] || fail "the helper isn't root's"
systemctl is-enabled -q input-configurator-helper.socket || fail "the helper's socket isn't enabled"
uinput_access || fail "no /dev/uinput access from the app's rule"
echo "ok: first run (version folder, current, unit, menu entry, helper, rule, uinput access)"
if command -v getenforce >/dev/null; then
  echo "info: SELinux $(getenforce); helper label: $(ls -Z "$helper" | cut -d' ' -f1)"
  denials=$(pkexec --disable-internal-agent sh -c \
    'ausearch -m avc -ts boot 2>/dev/null | grep -c input-configurator || true' </dev/null)
  [ "${denials:-0}" = 0 ] || fail "SELinux denied $denials accesses (ausearch -m avc)"
  echo "ok: no SELinux denial"
fi
# The download can go once installed (SPEC §6.3).
rm -rf "$dl/input-configurator-0.1.0"
answers || fail "the service needs the download"

# --- Update 0.1.0 → 0.2.0 --------------------------------------------------------------------
latest 0.2.0
"$data/current/input-configurator" --update || fail "the update failed"
[ "$(current)" = 0.2.0 ] || fail "current is $(current) after the update"
answers || fail "the new service doesn't answer"
ls "${XDG_CONFIG_HOME:-$HOME/.config}"/input-configurator/backups/before-update-0.1.0-0.2.0-*.icx \
  >/dev/null 2>&1 || fail "no before-update backup"
[ -d "$data/versions/0.1.0" ] || fail "the previous version wasn't kept"
echo "ok: update 0.1.0 → 0.2.0 (backup first, previous version kept)"

# --- A release whose service dies: rolled back -----------------------------------------------
latest 0.3.0
code=0
"$data/current/input-configurator" --update || code=$?
[ $code = 3 ] || fail "the broken update ended with $code, not 3 (rolled back)"
[ "$(current)" = 0.2.0 ] || fail "current is $(current) after the rollback"
answers || fail "the old service doesn't answer after the rollback"
[ ! -e "$data/versions/0.3.0" ] || fail "the broken version's folder stayed"
echo "ok: a service that dies at start is rolled back"

# --- A tampered release: refused, nothing changed --------------------------------------------
t=$mock/download/v0.2.1
mkdir -p "$t"
cp "$mock/download/v0.2.0/input-configurator-0.2.0.tar.gz" "$t/input-configurator-0.2.1.tar.gz"
cp "$mock/download/v0.2.0/input-configurator-0.2.0.tar.gz.minisig" "$t/input-configurator-0.2.1.tar.gz.minisig"
sed 's/0\.2\.0/0.2.1/g' "$mock/releases/v0.2.0.json" > "$mock/repos/test/releases/latest"
code=0
"$data/current/input-configurator" --update || code=$?
[ $code = 1 ] || fail "a release signed for another file ended with $code, not refused"
# One flipped byte in a real release's archive.
printf 'X' | dd of="$t/input-configurator-0.2.1.tar.gz" bs=1 seek=4096 conv=notrunc 2>/dev/null
code=0
"$data/current/input-configurator" --update || code=$?
[ $code = 1 ] || fail "a damaged archive ended with $code, not refused"
[ "$(current)" = 0.2.0 ] && answers || fail "a refused update changed something"
[ ! -e "$data/versions/0.2.1" ] || fail "a refused release was unpacked"
rm -rf "$t"
echo "ok: a release signed for another file, and a damaged one, are refused"

# --- Uninstall, keeping the configuration ----------------------------------------------------
"$data/current/input-configurator" --uninstall || fail "the uninstall failed"
! systemctl --user is-active -q input-configurator.service || fail "the service still runs"
[ ! -e "$data" ] && [ ! -e "$unit" ] || fail "user-level files stayed"
[ ! -e "$helper" ] && [ ! -e "$rule" ] || fail "the system parts stayed"
! systemctl is-enabled -q input-configurator-helper.socket 2>/dev/null || fail "the helper's socket stays"
[ -d "${XDG_CONFIG_HOME:-$HOME/.config}/input-configurator" ] || fail "the configuration went too"
if uinput_access; then
  echo "info: /dev/uinput access stays after the uninstall (until replug or reboot)"
else
  echo "info: /dev/uinput access is gone right after the uninstall"
fi
echo "ok: uninstall (service stopped, app and system parts removed, configuration kept)"
