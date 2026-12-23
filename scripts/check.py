#!/usr/bin/env python3
"""Every check, in one place. CI's jobs and people run the same commands.

    scripts/check.py                 what this branch's changes can break
    scripts/check.py --all           every check that runs on this machine
    scripts/check.py lint ui         these checks
    scripts/check.py --list          the checks and their commands
    scripts/check.py --plan          which checks the changes need, and why

A passing step prints one line. A failing one prints its output without build
progress, the path of the full log, and the command that reruns it. Every step
of a check runs even after a failure, so one run shows all of them.

Changes are measured from the merge base with --base (origin/main), committed
or not. A path no rule below knows runs everything: to skip work for a new
path, add it to RULES. .github/workflows/ci.yml has one job per check and asks
--plan which to run on a pull request; main and releases run them all.
"""

import argparse
import fnmatch
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
IN_CI = os.environ.get("GITHUB_ACTIONS") == "true"
# By path: on Windows a bare "bash" is WSL's.
BASH = shutil.which("bash") or "bash"
VERIFY = ".claude/skills/verify-openpasture/bin/verify"

UI_INSTALL = ("ui install", "cd ui && bun install --frozen-lockfile")
# op-server embeds ui/dist, so every Rust check needs it built.
UI_BUILD = ("ui build", "cd ui && bun run build")
# nextest runs test binaries in parallel; cargo test works, slower, without it.
TEST = "cargo nextest run --workspace --locked" if shutil.which("cargo-nextest") else "cargo test --workspace --locked"

# check -> [(step, shell command)]. A step named in SETUP stops its check when
# it fails; after any other failure the rest still run.
SETUP = {UI_INSTALL[0], UI_BUILD[0], "smoke: build", "smoke: launch"}
CHECKS = {
    "repo": [
        ("rustfmt", "cargo fmt --all --check"),
        ("versions agree", "python3 scripts/set-version.py --check"),
        ("no future dates in tests", "python3 scripts/check-test-dates.py --base {base}"),
        ("dev scripts stay local", "python3 scripts/check-local-only.py"),
        ("script tests", "python3 -m unittest discover -s scripts -p 'test_*.py'"),
        ("local-only guard", "bun test ./scripts/local-only.test.mjs"),
        ("protocol vectors", "scripts/compare-vectors.sh {opencollar}"),
    ],
    "ui": [
        UI_INSTALL,
        ("ui types", "cd ui && bun run typecheck"),
        ("ui lint", "cd ui && bun run lint"),
        ("ui tests", "cd ui && bun run test"),
        UI_BUILD,
    ],
    "lint": [UI_INSTALL, UI_BUILD, ("clippy", "cargo clippy --workspace --all-targets --locked -- -D warnings")],
    "test": [
        UI_INSTALL,
        UI_BUILD,
        ("rust tests", TEST),
        # nextest doesn't run these.
        ("doc tests", "cargo test --workspace --locked --doc"),
    ],
    # The real server with collar-sim's farm, driven like a farmer and a collar.
    "smoke": [
        UI_INSTALL,
        UI_BUILD,
        ("smoke: build", "cargo build --locked -p op-cli -p collar-sim"),
        ("smoke: launch", f"{VERIFY} launch || {{{{ {VERIFY} stop; exit 1; }}}}"),
        ("smoke: journeys", f"{VERIFY} all"),
        ("smoke: stop", f"{VERIFY} stop"),
    ],
    "deps": [
        ("licences, bans, advisories", "cargo deny --locked check"),
        ("ignored advisories in date", "python3 scripts/deny-ignores.py"),
        ("Apache crates stay GPL-free", "python3 scripts/check-apache-crates.py"),
        UI_INSTALL,
        ("ui shipped packages audit", "cd ui && bun audit --prod"),
        ("ui dev packages audit", "cd ui && bun audit --audit-level=high"),
        ("third-party notices", "python3 scripts/third-party-notices.py"),
    ],
    "windows": [
        UI_INSTALL,
        UI_BUILD,
        ("server builds", "cargo build --locked -p op-cli -p collar-sim"),
        ("protocol tests", "cargo test --locked -p op-protocol -p op-geo"),
    ],
}
# Checks that are another check on a different system: CI only.
CI_ONLY = {"macos": "lint and test on macOS", "windows": "the server on Windows"}
ALL = [*CHECKS, "macos"]

RUST = {"lint", "test", "smoke"}
PLATFORMS = {"macos", "windows"}
EVERYTHING = set(ALL)

# First match wins. "repo" always runs. fnmatch's * also matches "/".
RULES = [
    # Rust reads this one too (crates/op-core/tests/units_vectors.rs).
    ("ui/src/units.vectors.json", {"ui", "test"}),
    ("ui/package.json", {"ui", "deps", "smoke"}),
    ("ui/bun.lock", {"ui", "deps", "smoke"}),
    ("ui/*", {"ui", "smoke"}),
    ("deny.toml", {"deps"}),
    ("about.*", {"deps"}),
    ("*/Cargo.toml", RUST | PLATFORMS | {"deps"}),
    ("apps/desktop/*", {"lint", "test", "macos"}),
    ("crates/*", RUST),
    ("simulation/*", RUST),
    ("tools/*", RUST),
    # Embedded by op-engine.
    ("seed/*", RUST),
    ("skills/*", RUST),
    (".claude/skills/verify-openpasture/bin/*", {"smoke"}),
    (".claude/*", set()),
    ("docs/*", set()),
    ("packaging/*", set()),
    (".github/ISSUE_TEMPLATE/*", set()),
    (".github/pull_request_template.md", set()),
    (".github/CODEOWNERS", set()),
    (".gitignore", set()),
    ("LICENSE", set()),
    ("NOTICE", set()),
    *((f"{name}.md", set()) for name in ("AGENTS", "CHANGELOG", "CONTRIBUTING", "README", "SECURITY")),
]

# Build progress: true of every build, never the reason one failed.
NOISE = re.compile(
    r"^\s*(Compiling|Checking|Downloading|Downloaded|Updating|Locking|Adding|Fresh|Blocking|Finished|Running|Doc-tests)\s"
)
ANSI = re.compile(r"\x1b\[[0-9;]*[A-Za-z]")
TAIL = 250  # lines of a failure to show; the full log is kept
STEP_TIMEOUT = 40 * 60


def git(*args):
    return subprocess.run(["git", *args], cwd=ROOT, check=True, capture_output=True, text=True).stdout


def changed_files(base):
    merge_base = git("merge-base", base, "HEAD").strip()
    # --no-renames: a move counts at both ends.
    tracked = git("diff", "--name-only", "--no-renames", "-z", merge_base)
    untracked = git("ls-files", "--others", "--exclude-standard", "-z")
    return sorted({p for p in (tracked + untracked).split("\0") if p})


def checks_for(path):
    for pattern, checks in RULES:
        if fnmatch.fnmatchcase(path, pattern):
            return checks
    return EVERYTHING


def plan(paths):
    """{check: the first path that needs it}, in the order they run."""
    why = {"repo": "always"}
    for path in paths:
        for check in checks_for(path):
            why.setdefault(check, path)
    return {c: why[c] for c in ALL if c in why}


def run_step(command, log):
    """The exit code; output goes to the log. A step that hangs is killed."""
    with open(log, "wb") as out:
        p = subprocess.Popen(
            [BASH, "-c", command], cwd=ROOT, stdin=subprocess.DEVNULL, stdout=out,
            stderr=subprocess.STDOUT, start_new_session=True,
        )
        try:
            return p.wait(timeout=STEP_TIMEOUT)
        except BaseException as e:
            if hasattr(os, "killpg"):
                os.killpg(p.pid, signal.SIGKILL)
            else:
                p.kill()
            p.wait()
            if not isinstance(e, subprocess.TimeoutExpired):
                raise
            out.write(f"\nkilled: still running after {STEP_TIMEOUT // 60} minutes\n".encode())
            return 124


def show_failure(check, step, command, code, log):
    text = ANSI.sub("", log.read_text(errors="replace"))
    lines = [line for line in text.splitlines() if not NOISE.match(line)]
    if len(lines) > TAIL:
        lines = [f"... {len(lines) - TAIL} earlier lines are in the full log", *lines[-TAIL:]]
    print("\n".join(lines))
    print(f"FAIL  {step} (exit {code})\n      log:   {log}\n      rerun: {command}")
    if IN_CI:
        print(f"::error title={check}: {step}::Rerun locally: scripts/check.py {check}   or just: {command}")
    sys.stdout.flush()


def run_check(check, values, logs, done):
    """The steps that failed. `done` holds setup steps already run for another check."""
    failed = []
    print(f"== {check}", flush=True)
    for step, template in CHECKS[check]:
        command = template.format(**values)
        if command in done:
            continue
        log = logs / (re.sub(r"[^a-z0-9]+", "-", f"{check} {step}".lower()).strip("-") + ".log")
        start = time.monotonic()
        code = run_step(command, log)
        if code == 0:
            print(f"ok    {step} ({time.monotonic() - start:.0f}s)", flush=True)
            if step in (UI_INSTALL[0], UI_BUILD[0]):
                done.add(command)
            continue
        failed.append(f"{check}: {step}")
        show_failure(check, step, command, code, log)
        if step in SETUP:
            print(f"skip  the rest of {check}: it needs {step}", flush=True)
            break
    return failed


def opencollar(explicit):
    """A checkout to compare vectors with; compare-vectors.sh fails without one."""
    # Beside the main checkout, wherever this worktree is.
    main = Path(git("rev-parse", "--path-format=absolute", "--git-common-dir").strip()).parent
    return explicit or str(main.parent / "opencollar")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("checks", nargs="*", metavar="check", help=", ".join(CHECKS))
    ap.add_argument("--all", action="store_true")
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--plan", action="store_true", help="print the plan and run nothing")
    ap.add_argument("--base", default="origin/main")
    ap.add_argument("--opencollar", help="an opencollar checkout (default: next to this one)")
    a = ap.parse_args()

    values = {"base": a.base, "opencollar": opencollar(a.opencollar)}
    if a.list:
        for check, steps in CHECKS.items():
            print(check)
            for step, command in steps:
                print(f"  {step}: {command.format(**values)}")
        for check, what in CI_ONLY.items():
            print(f"{check}: {what} (CI only)")
        return 0
    if unknown := [c for c in a.checks if c not in CHECKS]:
        ap.error(f"no check named {', '.join(unknown)}; there are {', '.join(CHECKS)}")

    if a.checks:
        why = {c: "asked for" for c in a.checks}
    elif a.all:
        why = {c: "--all" for c in ALL}
    else:
        why = plan(changed_files(a.base))
    if not a.checks:
        for c in ALL:
            print(f"{c:8} {why.get(c, 'not needed')}")
    if a.plan:
        if out := os.environ.get("GITHUB_OUTPUT"):
            with open(out, "a") as f:
                f.write(f"checks={json.dumps(list(why))}\n")
        return 0

    logs = Path(tempfile.mkdtemp(prefix="check-", dir=os.environ.get("RUNNER_TEMP")))
    failed, done = [], set()
    for check in why:
        if check not in CI_ONLY or check in a.checks:
            failed += run_check(check, values, logs, done)
    if left := [c for c in why if c in CI_ONLY and c not in a.checks]:
        print(f"left to CI: {', '.join(left)}")
    print(f"\nFAILED: {'; '.join(failed)}" if failed else "\nall passed")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
