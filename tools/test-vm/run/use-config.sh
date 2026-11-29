#!/bin/sh
# Installs a configuration fixture (`fixtures/<name>/`) as ~/.config/input-configurator/, or
# none at all with `none` (a first run).
set -e
rm -rf ~/.config/input-configurator
if [ "$1" != none ]; then
  mkdir -p ~/.config
  cp -r "$(dirname "$0")/../fixtures/$1" ~/.config/input-configurator
fi
