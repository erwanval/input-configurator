#!/bin/sh
# Leaves the graphical session for $1 seconds (a text console, VT 6), prints `access.sh $2` just
# before switching back, then switches back to the session's own VT.
S=$(loginctl show-user "$USER" -p Display --value)
V=$(loginctl show-session "$S" -p VTNr --value)
pkexec chvt 6 </dev/null
sleep "$1"
sh "$(dirname "$0")/access.sh" "$2"
pkexec chvt "$V" </dev/null
sleep 1
