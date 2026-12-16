#!/usr/bin/env python3
"""Fail if a QML hex color literal has an invalid length.

Qt refuses to load a component with a malformed color ("Invalid property assignment: color
expected"), and a component that fails to load closes the whole app at startup.
Valid: #RGB, #RRGGBB, #AARRGGBB.
"""
import pathlib
import re
import sys

root = pathlib.Path(__file__).resolve().parents[1] / "opennow-qt" / "qml"
bad = []
for path in sorted(root.rglob("*.qml")):
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        for match in re.finditer(r'"#([0-9A-Fa-f]+)"', line):
            if len(match.group(1)) not in (3, 6, 8):
                bad.append(f"{path.relative_to(root.parent)}:{number}: {match.group(0)}")
if bad:
    print("Malformed QML color literals:\n" + "\n".join(bad))
    sys.exit(1)
print("QML color literals OK")
