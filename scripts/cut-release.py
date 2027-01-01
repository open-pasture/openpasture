#!/usr/bin/env python3
"""Write everything a release changes in the repo. Commits and tags nothing.

    scripts/cut-release.py            # what the next release would hold
    scripts/cut-release.py minor      # 0.2.2 -> 0.3.0: new features
    scripts/cut-release.py patch      # 0.2.2 -> 0.2.3: fixes only
    scripts/cut-release.py 0.3.0-rc.1 # this version

It sets the version (set-version.py), names the Unreleased section of
CHANGELOG.md, and records the new migrations in migrations/SHIPPED. Then open
a pull request and tag its merge commit: docs/RELEASING.md.
"""

from __future__ import annotations

import hashlib
import re
import subprocess
import sys
from datetime import date
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CHANGELOG = ROOT / "CHANGELOG.md"
MIGRATIONS = ROOT / "crates/op-core/migrations"
SET_VERSION = ROOT / "scripts/set-version.py"


def next_version(current: str, bump: str) -> str:
    major, minor, patch = (int(n) for n in current.split("-")[0].split("."))
    if bump == "minor":
        return f"{major}.{minor + 1}.0"
    if bump == "patch":
        return f"{major}.{minor}.{patch + 1}"
    return bump.removeprefix("v")


def unreleased(changelog: str) -> str:
    """What the next release's notes would say."""
    section = re.search(r"^## Unreleased\n(.*?)(?=^## |\Z)", changelog, re.S | re.M)
    if not section:
        sys.exit("CHANGELOG.md has no Unreleased section")
    return section.group(1).strip()


def name_release(changelog: str, version: str, day: str) -> str:
    return changelog.replace("## Unreleased\n", f"## Unreleased\n\n## {version} ({day})\n", 1)


def new_migrations(shipped: str, directory: Path) -> list[str]:
    """SHIPPED lines for the migrations it doesn't list yet."""
    listed = {line.split()[2] for line in shipped.splitlines() if line.strip() and not line.startswith("#")}
    return [
        f"{f.name.split('_')[0]} {hashlib.sha384(f.read_bytes()).hexdigest()} {f.name}"
        for f in sorted(directory.glob("*.sql"))
        if f.name not in listed
    ]


def main() -> None:
    args = sys.argv[1:]
    if len(args) > 1 or (args and args[0].startswith("-")):
        sys.exit("usage: cut-release.py [minor | patch | <version>]")
    current = re.search(r'^version = "(.*)"$', (ROOT / "Cargo.toml").read_text(), re.M).group(1)
    changelog = CHANGELOG.read_text()
    notes = unreleased(changelog)
    shipped = (MIGRATIONS / "SHIPPED").read_text()
    migrations = new_migrations(shipped, MIGRATIONS)
    if not args:
        print(f"Released: {current}. New migrations: {len(migrations)}. Unreleased:\n\n{notes or '(nothing)'}")
        return
    if not notes:
        sys.exit("nothing under Unreleased in CHANGELOG.md, so there is nothing to release")
    version = next_version(current, args[0])
    subprocess.run([sys.executable, SET_VERSION, version], check=True)
    CHANGELOG.write_text(name_release(changelog, version, date.today().isoformat()))
    if migrations:
        (MIGRATIONS / "SHIPPED").write_text("\n".join([shipped.rstrip("\n"), f"# v{version}", *migrations]) + "\n")
    print(f"{len(migrations)} migrations recorded. Commit as \"Release {version}\" and open a pull request.")


if __name__ == "__main__":
    main()
