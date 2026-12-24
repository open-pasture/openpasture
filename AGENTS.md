# Agents

Project skills live in `.claude/skills/`. Read the one that fits the task before you start: `cody-mode` for how to work here.

## Checking your work

`scripts/check.py` holds every check, and CI's jobs run it, so a red job is the same command here.

- While you work, run the narrowest thing: `cargo nextest run -p op-engine schedules`, `cd ui && bun test src/units.test.ts`.
- Before you push: `scripts/check.py`. It runs what your changes can break, prints one line per passing step, and for a failure prints the output and the command that reruns it.
- On a pull request read one result, `gate`. When it is red, `gh run view <run> --log-failed` shows only the failures. Reproduce with `scripts/check.py <job>`.
- macOS and Windows run on a pull request only when dependencies, the desktop app or the pipeline change; `main` always runs them. For code under `cfg(target_os)`, `cfg(windows)` or `cfg(unix)`, ask for them: `gh workflow run ci.yml --ref <branch>`.
- `gate` passes with a warning when GitHub had no Mac to run `macos` on. Rerun it later with `gh run rerun <run> --failed`; a release needs it to pass.
- No retries. A test that fails sometimes is a bug: fix it or delete it.

## Rules and what enforces them

Each rule here is a mistake agents made more than once. A check now fails on it, so this table is a map, not the guard. When an operator corrects a mistake, fix it, then add its rule here with what enforces it. If a rule is here and nothing enforces it, enforce it in the same change.

| Rule | Enforced by | Run locally |
| --- | --- | --- |
| op-protocol's vectors match opencollar's at a named commit. Move them only with `scripts/sync-vectors.sh`, which copies the files and writes `crates/op-protocol/OPENCOLLAR_REF` together. | CI `repo`: `scripts/compare-vectors.sh` fails on any difference, and on a missing or empty pin (no skip). The daily `vectors drift` workflow compares with opencollar's main. | `scripts/compare-vectors.sh ~/code/opencollar` (add `origin/main` for the drift check) |
| A test never writes out a date on or after today. Derive it from the clock (`saturday_before_next_fall_back` in `crates/op-engine/tests/schedules.rs`). Pure calendar math that never meets the clock carries `fixed-date: <why>` on its line. | CI `repo`: `scripts/check-test-dates.py` checks the lines a change adds. | `scripts/check-test-dates.py` |
| Scripts, soak runs and verification drivers never reach staging or production. Every server address goes through `local_only()`/`local_hostport()` (`scripts/local_only.py`) or `localOnly()` (`scripts/local-only.mjs`) before the first request. | CI `repo`: `scripts/check-local-only.py`, and the guards' tests (`scripts/test_local_only.py`, `scripts/local-only.test.mjs`). | `scripts/check-local-only.py` |
| A check exists once, in `scripts/check.py`, and runs whenever a change can break it. A path with no rule there runs everything. | CI `repo`: `scripts/test_check.py` fails when a check has no CI job, when `gate` doesn't wait for a job, or when Rust reads a directory no rule covers. | `python3 -m unittest discover -s scripts` |

Exceptions go on the offending line with a reason, an expiry date and the name of the person who approved them.
