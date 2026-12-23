#!/usr/bin/env python3
"""op-protocol and op-geo are Apache-2.0: fail if either reaches a GPL-family crate."""

import subprocess
import sys

bad = 0
for crate in ("op-protocol", "op-geo"):
    tree = subprocess.run(
        ["cargo", "tree", "--locked", "-p", crate, "-e", "normal,build", "--prefix", "none", "--format", "{p} {l}"],
        check=True, capture_output=True, text=True,
    ).stdout
    for line in sorted({line for line in tree.splitlines() if "GPL" in line}):
        bad += 1
        print(f"{crate} (Apache-2.0) depends on a GPL-family crate, see deny.toml: {line}")
sys.exit(1 if bad else 0)
