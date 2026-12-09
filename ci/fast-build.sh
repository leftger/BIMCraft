#!/usr/bin/env bash
# Builds, checks or tests with ci/fast-build.toml — the workspace's own crates without debug info — in a
# target dir of its own. The profile is part of every crate's fingerprint, so alternating this with a plain
# `cargo build` rebuilds all of the workspace's crates on every switch (the file's own note counts 163 of
# them on Windows), which is the time the profile was meant to save. Keeping the fast build in target/fast
# means the two caches never meet, and the plain build keeps its line tables for backtraces.
#
# usage: ci/fast-build.sh [build|check|test] [ARGS...]      (the arguments go to cargo as they are)
set -euo pipefail
[ $# -eq 0 ] && set -- build
here=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
exec env CARGO_TARGET_DIR="$here/target/fast" cargo --config "$here/ci/fast-build.toml" "$@"
