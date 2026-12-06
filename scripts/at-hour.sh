#!/usr/bin/env bash
# A cargo test runner that runs each test binary with the wall clock at
# today's AT_HOUR (HH:MM, UTC), through libfaketime. The monotonic clock and
# file times are left alone, so tokio's timers and the build are unaffected.
#
# A test that builds its fixtures from a calendar day ("yesterday 10:00",
# "today's midnight") while the code under test measures back from now passes
# at some hours and fails at others. CI runs the suite at fixed hours
# (.github/workflows/ci.yml, "tests at fixed hours"), so such a test fails on
# every run instead of on the day CI happens to start at the wrong hour.
#
#   AT_HOUR=23:50 CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER="$PWD/scripts/at-hour.sh" \
#     cargo test --workspace --locked
#
# Linux only (GNU date, LD_PRELOAD). Ubuntu: apt-get install faketime.
set -euo pipefail
lib=${FAKETIME_LIB:-/usr/lib/x86_64-linux-gnu/faketime/libfaketime.so.1}
[ -r "$lib" ] || { echo "at-hour.sh: no libfaketime at $lib (apt-get install faketime, or set FAKETIME_LIB)" >&2; exit 2; }
now=$(date -u +%s)
at=$(date -u -d "today ${AT_HOUR:?set AT_HOUR=HH:MM (UTC)}" +%s)
export LD_PRELOAD="$lib${LD_PRELOAD:+:$LD_PRELOAD}"
export FAKETIME="$(printf '%+d' $((at - now)))" FAKETIME_DONT_FAKE_MONOTONIC=1 NO_FAKE_STAT=1
exec "$@"
