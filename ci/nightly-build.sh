#!/usr/bin/env bash
# A build with nightly's parallel frontend: `-Zthreads` runs rustc's type checking on several threads, the
# half of bimcraft-core's compile that no amount of `-j` reaches. Measured on a 32-core, 24 GB machine, a
# clean 401-crate `cargo build --workspace` took 150 s on stable and 129 s this way, at 10 GB of rustc
# instead of 7. It is a different compiler and different flags, so it gets a target dir of its own:
# do not point it at target/, which the stable builds watch.
#
# RUSTFLAGS replaces a cargo config's rustflags wholesale, so the linker argument this machine's
# ~/.cargo/config.toml sets is repeated here. Set THREADS to change the frontend's threads.
#
# usage: ci/nightly-build.sh [build|check|test] [ARGS...]
set -euo pipefail
[ $# -eq 0 ] && set -- build
here=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
threads=${THREADS:-8}
if ! rustup run nightly rustc --version >/dev/null 2>&1; then
  echo "ci/nightly-build.sh: no nightly toolchain (rustup toolchain install nightly)" >&2
  exit 1
fi
flags="${RUSTFLAGS:-} -Zthreads=$threads"
[ "$(uname -s)" = "Linux" ] && flags="$flags -C link-arg=-fuse-ld=lld"
exec env CARGO_TARGET_DIR="$here/target/nightly" RUSTFLAGS="$flags" cargo +nightly "$@"
