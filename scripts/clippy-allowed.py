#!/usr/bin/env python3
"""Hold the clippy lints Cargo.toml allows workspace-wide to the hits they had.

`[workspace.lints.clippy]` allows lints that fired when CI first ran clippy,
"until the code is fixed". An allowed lint is silent, so new code adds hits
and a fixed lint keeps its line. This runs clippy once with every allowed lint
turned back on, counts each lint's hits, and compares them with
scripts/clippy-allowed.json:

- more hits than recorded: new code trips an allowed lint. Fix the new hit.
- fewer: someone fixed some. Lower the count in clippy-allowed.json (--update),
  and at 0 delete the lint's line in Cargo.toml and its entry here.
- a lint allowed in Cargo.toml with no count here (or the reverse): add or drop it.

Usage: scripts/clippy-allowed.py [--update]
"""

import argparse
import collections
import json
import pathlib
import subprocess
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent
BASELINE = ROOT / "scripts" / "clippy-allowed.json"


def allowed() -> list[str]:
    lints = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["lints"]["clippy"]
    return sorted(k for k, v in lints.items() if (v if isinstance(v, str) else v.get("level")) == "allow")


def hits(lints: list[str]) -> dict[str, list[str]]:
    cmd = ["cargo", "clippy", "--workspace", "--all-targets", "--locked", "--message-format=json", "--"]
    for lint in lints:
        cmd += ["-W", f"clippy::{lint}"]
    out = subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True)
    found: dict[str, set[str]] = collections.defaultdict(set)
    for line in out.stdout.splitlines():
        try:
            msg = json.loads(line)
        except json.JSONDecodeError:
            continue
        if msg.get("reason") != "compiler-message":
            continue
        d = msg["message"]
        code = (d.get("code") or {}).get("code") or ""
        lint = code.removeprefix("clippy::")
        if lint not in lints:
            continue
        span = next((s for s in d["spans"] if s["is_primary"]), d["spans"][0] if d["spans"] else None)
        found[lint].add(f"{span['file_name']}:{span['line_start']}:{span['column_start']}" if span else "?")
    if out.returncode != 0 and not found:
        sys.stderr.write(out.stderr[-4000:])
        sys.exit(f"clippy-allowed: cargo clippy failed ({out.returncode})")
    return {k: sorted(v) for k, v in found.items()}


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--update", action="store_true", help="write today's counts to clippy-allowed.json")
    args = ap.parse_args()

    lints = allowed()
    found = hits(lints)
    counts = {lint: len(found.get(lint, [])) for lint in lints}
    if args.update:
        BASELINE.write_text(json.dumps(counts, indent=2, sort_keys=True) + "\n")
        print(f"wrote {BASELINE.relative_to(ROOT)}")
        return 0

    base = json.loads(BASELINE.read_text()) if BASELINE.exists() else {}
    errors = []
    for lint in sorted(set(lints) | set(base)):
        now, was = counts.get(lint), base.get(lint)
        if was is None:
            errors.append(f"clippy::{lint} is allowed in Cargo.toml but has no count in scripts/clippy-allowed.json. Fix its {now} hits instead of allowing it.")
        elif now is None:
            errors.append(f"clippy::{lint} has a count in scripts/clippy-allowed.json but Cargo.toml no longer allows it: drop the entry.")
        elif now == 0:
            errors.append(f"clippy::{lint} is clean: delete `{lint} = \"allow\"` from Cargo.toml and its entry from scripts/clippy-allowed.json.")
        elif now > was:
            spots = "\n    ".join(found[lint])
            errors.append(f"clippy::{lint} has {now} hits, {now - was} more than the {was} allowed. Fix the new one (allowed lints are for code that predates CI's clippy):\n    {spots}")
        elif now < was:
            errors.append(f"clippy::{lint} is down to {now} hits from {was}: run scripts/clippy-allowed.py --update to lock it in.")
    for e in errors:
        print(f"error: {e}")
    if not errors:
        print(f"clippy-allowed: {len(lints)} allowed lints, {sum(counts.values())} hits, none new")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
