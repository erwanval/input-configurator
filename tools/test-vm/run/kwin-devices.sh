#!/bin/sh
# Prints KWin's input device signals (deviceAdded, deviceRemoved) for $1 seconds, each with the
# wall-clock time it was read, to compare with `ic-sim settle` (ROADMAP M1, settle delay).
timeout "$1" stdbuf -oL gdbus monitor --session --dest org.kde.KWin \
    --object-path /org/kde/KWin/InputDevice |
  while IFS= read -r line; do
    echo "$(date +%s.%6N) $line"
  done
