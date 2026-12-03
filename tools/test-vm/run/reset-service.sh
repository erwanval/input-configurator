#!/bin/sh
# Starts a scenario from scratch: the service stopped (also one started outside the unit), no
# test hook set, no configuration, no state file and no runtime files (slot map, crash-loop
# guard, test hook markers). Notes the time, for journal.sh.
# A scenario that failed on a text console (chvt) leaves the session inactive, without access to
# /dev/uinput: every later scenario would fail. Back to the session's own virtual terminal.
S=$(loginctl show-user "$USER" -p Display --value)
if [ -n "$S" ] && [ "$(loginctl show-session "$S" -p Active --value)" != yes ]; then
  pkexec chvt "$(loginctl show-session "$S" -p VTNr --value)" </dev/null
  sleep 1
fi
systemctl --user stop input-configurator 2>/dev/null
systemctl --user reset-failed input-configurator 2>/dev/null
# A service a scenario started outside the unit (matched by its whole command line).
pkill -TERM -f '^(.*/)?input-configurator-service(-sim)?$' 2>/dev/null && sleep 1
systemctl --user unset-environment IC_TEST_STUCK_ENGINE IC_TEST_STUCK_READER IC_TEST_RECORDING_LIMIT_MS
rm -rf ~/.config/input-configurator ~/.local/state/input-configurator "$XDG_RUNTIME_DIR/input-configurator"
sleep 1 # journal timestamps have 1 s resolution in --since
date +%s > "$(dirname "$0")/../t0"
