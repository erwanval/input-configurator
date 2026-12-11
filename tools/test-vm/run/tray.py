#!/usr/bin/env python3
"""Reads and clicks the service's tray icon over the session bus, as the desktop's tray does
(StatusNotifierItem and com.canonical.dbusmenu, SPEC §7.10). Run as the session's user.

  tray.py find               the item's bus name and path; exit 1 if it isn't registered
  tray.py tooltip            the tooltip's text
  tray.py badge              the icon's badge: none, paused, recording or error
  tray.py menu               one line per menu item: "(x) " marks the chosen profile,
                             " [disabled]" a disabled item, "---" a separator
  tray.py click <label>      clicks the item with that label
  tray.py left-click         a left click on the icon, as Plasma does it: the menu when the item
                             says it is one (ItemIsMenu, exit 1), else its Activate method
"""
import json
import subprocess
import sys


def busctl(*args):
    # `--`: the arguments of a call may start with "-" (`-1`).
    run = subprocess.run(["busctl", "--user", "--json=short", "--", *args],
                         capture_output=True, text=True)
    if run.returncode != 0:
        raise RuntimeError(f"busctl {' '.join(args)}: {run.stderr.strip()}")
    return json.loads(run.stdout) if run.stdout.strip() else None


def prop(dest, path, iface, name):
    return busctl("get-property", dest, path, iface, name)["data"]


def find():
    items = prop("org.kde.StatusNotifierWatcher", "/StatusNotifierWatcher",
                 "org.kde.StatusNotifierWatcher", "RegisteredStatusNotifierItems")
    for item in items:
        # "<bus name>/<path>", or a bare bus name for the default path.
        dest, slash, path = item.partition("/")
        path = "/" + path if slash else "/StatusNotifierItem"
        try:
            if prop(dest, path, "org.kde.StatusNotifierItem", "Id") == "input-configurator":
                return dest, path
        except RuntimeError:
            continue
    return None


def item():
    found = find()
    if not found:
        sys.exit("no tray item for input-configurator")
    return found


def badge(dest, path):
    """The badge from one pixel of the 48-pixel picture, at grid (18, 16): inside the badge,
    clear of the paused badge's bars."""
    for w, h, data in prop(dest, path, "org.kde.StatusNotifierItem", "IconPixmap"):
        if w != 48:
            continue
        i = (32 * w + 36) * 4
        a, r, g, b = data[i:i + 4]
        if a < 128:
            return "none"
        if b > r and b > g:
            return "paused"
        if r > 180 and g < 100:
            return "recording"
        if r < 120 and g < 120 and b < 60:
            return "error"
        return f"unknown {a},{r},{g},{b}"
    return "no 48-pixel picture"


def layout(dest, path):
    menu = prop(dest, path, "org.kde.StatusNotifierItem", "Menu")
    data = busctl("call", dest, menu, "com.canonical.dbusmenu", "GetLayout", "iias",
                  "0", "-1", "0")["data"]
    lines = []

    def walk(node):
        ident, props, children = node
        get = lambda k, d=None: props.get(k, {}).get("data", d)
        if ident != 0 and get("visible", True):
            if get("type") == "separator":
                lines.append((ident, "---"))
            else:
                text = get("label", "").replace("__", "\0").replace("_", "").replace("\0", "_")
                mark = "(x) " if get("toggle-type") == "radio" and get("toggle-state") == 1 else ""
                off = "" if get("enabled", True) else " [disabled]"
                lines.append((ident, mark + text + off, text))
        for c in children:
            walk(c["data"])

    walk(data[1])
    return menu, lines


def main():
    cmd = sys.argv[1:]
    if cmd == ["find"]:
        found = find()
        if not found:
            print("no tray item")
            sys.exit(1)
        print(*found)
    elif cmd == ["tooltip"]:
        dest, path = item()
        icon, pixmaps, title, text = prop(dest, path, "org.kde.StatusNotifierItem", "ToolTip")
        print(f"{title}: {text}")
    elif cmd == ["badge"]:
        print(badge(*item()))
    elif cmd == ["menu"]:
        for line in layout(*item())[1]:
            print(line[1])
    elif len(cmd) == 2 and cmd[0] == "click":
        dest, path = item()
        menu, lines = layout(dest, path)
        ids = [l[0] for l in lines if len(l) == 3 and l[2] == cmd[1]]
        if not ids:
            sys.exit(f"no menu item {cmd[1]!r}")
        busctl("call", dest, menu, "com.canonical.dbusmenu", "Event", "isvu", str(ids[0]),
               "clicked", "s", "", "0")
        print(f"clicked {cmd[1]}")
    elif cmd == ["left-click"]:
        dest, path = item()
        if prop(dest, path, "org.kde.StatusNotifierItem", "ItemIsMenu"):
            print("ItemIsMenu: a left click opens the menu")
            sys.exit(1)
        busctl("call", dest, path, "org.kde.StatusNotifierItem", "Activate", "ii", "0", "0")
        print("activated")
    else:
        sys.exit(__doc__)


main()
