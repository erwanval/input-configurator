#!/bin/sh
# Starts a scenario from scratch: the service stopped, no test hook set, no state file and no
# runtime files (slot map, crash-loop guard, test hook markers). Notes the time, for journal.sh.
systemctl --user stop input-configurator 2>/dev/null
systemctl --user reset-failed input-configurator 2>/dev/null
systemctl --user unset-environment IC_TEST_STUCK_ENGINE IC_TEST_STUCK_READER
rm -rf ~/.local/state/input-configurator "$XDG_RUNTIME_DIR/input-configurator"
sleep 1 # journal timestamps have 1 s resolution in --since
date +%s > "$(dirname "$0")/../t0"
