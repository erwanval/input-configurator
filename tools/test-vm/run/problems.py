#!/usr/bin/env python3
"""Reads `ic-sim gui-request '"config"'` on stdin and prints one line per item file: its path,
then `broken` or `ok`, then `last-good` when its last good version is still in use. A layer 2
scenario can then expect one file's state without depending on the JSON's field order."""
import json
import sys

for line in sys.stdin:
    line = line.strip()
    if not line.startswith("{"):
        print(line)
        continue
    reply = json.loads(line)
    for item in reply.get("config", {}).get("items", []):
        state = "broken" if item.get("problem") else "ok"
        extra = " last-good" if item.get("last-good") else ""
        print(f"{item['path']} {state}{extra}")
