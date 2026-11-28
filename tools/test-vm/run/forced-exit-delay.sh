#!/bin/sh
# Prints how long after the emergency stop fired the forced exit came (ADR 0016: 200 ms), from
# the journal's monotonic timestamps, and fails outside 190–400 ms.
t0=$(cat "$(dirname "$0")/../t0")
journalctl --user -u input-configurator --no-pager -o short-monotonic --since "@$t0" |
  awk '
    { t = $0; sub(/^\[ */, "", t); sub(/\].*/, "", t) }
    /emergency stop: the combo was held/ { fired = t }
    /within 200 ms/ { forced = t }
    END {
      if (fired == "" || forced == "") { print "no emergency stop or forced exit in the journal"; exit 1 }
      ms = (forced - fired) * 1000
      printf "forced exit %.0f ms after the stop\n", ms
      exit (ms >= 190 && ms <= 400) ? 0 : 1
    }'
