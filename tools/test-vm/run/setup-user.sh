#!/bin/sh
# Test layer 2 (ADR 0012), as the test user: installs the service's user unit
# (data/systemd/input-configurator.service) running the test build from ~/ic-test/bin.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p ~/.config/systemd/user
sed "s|@EXEC@|$here/bin/input-configurator-service-sim|g" \
  "$here/systemd/input-configurator.service" > ~/.config/systemd/user/input-configurator.service
systemctl --user daemon-reload
