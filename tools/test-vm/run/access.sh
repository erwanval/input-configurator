#!/bin/sh
# Whether the test user can open the event and js nodes of the input devices whose phys starts
# with $1: what the controller helper's hides change (SPEC §5.2 Ghost controller). One line per
# node: `<node> mode <octal mode> <owner>:<group> readable|unreadable` (access(2), ACLs included).
found=
for d in /sys/class/input/input*; do
  case "$(cat "$d/phys" 2>/dev/null)" in "$1"*) ;; *) continue ;; esac
  for n in "$d"/event* "$d"/js*; do
    [ -e "$n" ] || continue
    node=/dev/input/$(basename "$n")
    if [ -r "$node" ]; then r=readable; else r=unreadable; fi
    echo "$(basename "$n") mode $(stat -c '%a %U:%G' "$node") $r"
    found=1
  done
done
[ -n "$found" ] || { echo "no input device with phys $1*" >&2; exit 1; }
