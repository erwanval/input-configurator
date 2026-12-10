#!/bin/sh
# Test layer 5 (ADR 0012, ADR 0020): a real release before it's published (docs/releasing.md).
# `cargo xtask release <version>` puts it in the release mock's `real/` part (`real/new`), with
# the latest published release (`real/previous`) when there is one. This installs the previous
# release with the quick install script (README) and updates it to the new one through the mock,
# or, without one, installs the new one with the script; then uninstalls. Skipped when no real
# release is in the mock (exit status 77, which the VM runner reports as skipped).
# Run by `cargo xtask test 5` as the test user over SSH, after 00-harness.sh.
set -eu
cd "$(dirname "$0")/.."
here=$PWD
fail() { echo "FAIL: $*"; exit 1; }
mock=$here/release-mock
real=$mock/real
if [ ! -f "$real/new" ]; then
  echo "skipped: no real release in the mock (cargo xtask release <version>)"
  exit 77
fi
new=$(cat "$real/new")
previous=$(cat "$real/previous" 2>/dev/null || true)

python3 -m http.server -d "$mock" --bind 127.0.0.1 8765 >/dev/null 2>&1 &
server=$!
trap 'kill $server 2>/dev/null' EXIT
# A real build, and the install script, check GitHub; this points them at the mock (ADR 0020).
export IC_RELEASES_URL=http://127.0.0.1:8765/real/latest
latest() { cp "$real/releases/v$1.json" "$real/latest"; }
first=${previous:-$new}
latest "$first"
i=0
until curl -sf -o /dev/null "$IC_RELEASES_URL"; do
  i=$((i + 1)); [ $i -lt 50 ] || fail "the release mock didn't start"; sleep 0.2
done

data=${XDG_DATA_HOME:-$HOME/.local/share}/input-configurator
helper=/usr/local/libexec/input-configurator/input-configurator-helper
rule=/etc/udev/rules.d/70-input-configurator.rules
current() { basename "$(readlink "$data/current" 2>/dev/null || echo none)"; }
answers() { "$data/current/input-configurator-service" status >/dev/null 2>&1; }

# --- First run, with the install script: the previous release if there is one, else the new one
sh "$here/install.sh" || fail "the install script failed on $first"
[ "$(current)" = "$first" ] || fail "current is $(current), not $first"
systemctl --user is-active -q input-configurator.service || fail "the service isn't running"
answers || fail "the service doesn't answer"
[ -x "$helper" ] && [ -f "$rule" ] || fail "the root step didn't install the helper and the rule"
systemctl is-enabled -q input-configurator-helper.socket || fail "the helper's socket isn't enabled"
echo "ok: first run of $first, with the install script"
if command -v getenforce >/dev/null; then
  denials=$(pkexec --disable-internal-agent sh -c \
    'ausearch -m avc -ts boot 2>/dev/null | grep -c input-configurator || true' </dev/null)
  [ "${denials:-0}" = 0 ] || fail "SELinux denied $denials accesses (ausearch -m avc)"
  echo "ok: no SELinux denial ($(getenforce))"
fi

# --- Update from the published release -------------------------------------------------------
if [ -n "$previous" ]; then
  latest "$new"
  "$data/current/input-configurator" --update || fail "the update $previous → $new failed"
  [ "$(current)" = "$new" ] || fail "current is $(current) after the update"
  answers || fail "the new service doesn't answer"
  ls "${XDG_CONFIG_HOME:-$HOME/.config}"/input-configurator/backups/before-update-"$previous-$new"-*.icx \
    >/dev/null 2>&1 || fail "no before-update backup"
  echo "ok: update $previous → $new"
fi
# The installed release is the latest: nothing to do.
"$data/current/input-configurator" --update | grep -q "is the latest" ||
  fail "$new doesn't see itself as the latest"

# --- Uninstall --------------------------------------------------------------------------------
"$data/current/input-configurator" --uninstall || fail "the uninstall failed"
[ ! -e "$data" ] && [ ! -e "$helper" ] && [ ! -e "$rule" ] || fail "files stayed after the uninstall"
echo "ok: release $new (uninstalled)"
