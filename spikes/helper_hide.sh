#!/bin/sh
# Spike (ROADMAP M2 step 6): the root helper's hide and restore, by hand, as SPEC §6.3 and
# §5.2 Ghost controller describe them. Test VMs only (AGENTS.md Safety): run as root.
#
#   helper_hide.sh hide <vid> <pid> [announce]
#       Rules in /run/udev/rules.d/ for that pad type's joystick nodes (physical devices only):
#       72-input-configurator-hide.rules (mode 0000, root, no uaccess, before 73-seat-late
#       applies it) and 99-zz-input-configurator-hide.rules (uaccess removed again after later
#       rules, e.g. InputPlumber's 90-). Then udev applies them, ACLs are cleared, and with
#       `announce` the nodes are announced removed and added again (synthetic events), so
#       programs that hold them open drop them.
#   helper_hide.sh restore [announce]
#       Removes the rules and applies the defaults again.
#   helper_hide.sh state
#       Each joystick event and js node: mode, owner, ACL, udev tags, inputN.
set -eu
RULES=/run/udev/rules.d
HIDE="$RULES/72-input-configurator-hide.rules"
LATE="$RULES/99-zz-input-configurator-hide.rules"

pads() {
    for d in /sys/class/input/event* /sys/class/input/js*; do
        [ -e "$d" ] || continue
        props=$(udevadm info -q property -p "$d" 2>/dev/null) || continue
        echo "$props" | grep -q '^ID_INPUT_JOYSTICK=1' || continue
        echo "$d"
    done
}

apply() {
    udevadm control --reload
    for d in $(pads); do
        node=/dev/input/$(basename "$d")
        setfacl -b "$node" 2>/dev/null || true
        if [ "${1:-}" = announce ]; then
            udevadm trigger --action=remove "$d"
            udevadm trigger --action=add "$d"
        else
            udevadm trigger --action=change "$d"
        fi
    done
    udevadm settle
}

case "${1:-}" in
hide)
    vid=$2 pid=$3
    mkdir -p "$RULES"
    match="SUBSYSTEM==\"input\", KERNEL==\"event*|js*\", DEVPATH!=\"/devices/virtual/*\", ATTRS{id/vendor}==\"$vid\", ATTRS{id/product}==\"$pid\""
    printf '%s\n' "# Input Configurator spike: hide $vid:$pid" \
        "ACTION==\"add|change\", $match, TAG-=\"uaccess\", MODE:=\"0000\", GROUP:=\"root\", OWNER:=\"root\"" > "$HIDE"
    printf '%s\n' "# Input Configurator spike: uaccess removed again after later rules" \
        "ACTION==\"add|change\", $match, TAG-=\"uaccess\"" > "$LATE"
    apply "${4:-}"
    ;;
restore)
    rm -f "$HIDE" "$LATE"
    apply "${2:-}"
    ;;
state)
    for d in $(pads); do
        node=/dev/input/$(basename "$d")
        input=$(basename "$(readlink -f "$d/device")")
        ids="$(cat "$d/device/id/vendor" 2>/dev/null):$(cat "$d/device/id/product" 2>/dev/null)"
        tags=$(udevadm info -q property -p "$d" | sed -n 's/^CURRENT_TAGS=//p')
        acl=$(getfacl -p "$node" 2>/dev/null | grep '^user:[^:]' | tr '\n' ' ')
        echo "$node $ids $input $(stat -c '%a %U:%G' "$node") acl=[${acl}] tags=$tags"
    done
    ;;
*)
    sed -n '2,20p' "$0"
    exit 1
    ;;
esac
