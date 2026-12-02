#!/bin/sh
# The controller helper's journal (a system unit) since the scenario's reset-service.sh.
exec journalctl -u input-configurator-helper --no-pager -o cat \
  --since "@$(cat "$(dirname "$0")/../t0")"
