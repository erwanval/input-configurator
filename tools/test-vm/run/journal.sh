#!/bin/sh
# The service's journal since the scenario's reset-service.sh, with the user manager's lines.
exec journalctl --user -u input-configurator --no-pager -o cat \
  --since "@$(cat "$(dirname "$0")/../t0")"
