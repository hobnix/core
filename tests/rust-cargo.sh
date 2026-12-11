#!/usr/bin/env bash
# The local routine for rust/ (docs/CODE-PRACTICES.md "Rust: checks"): cargo fmt --check, clippy and test with all features, the SDK built
# alone. `scripts/dev/t changed` picks it for any change under rust/ (scripts/dev/tests-for.sh). Skipped (77) without cargo, off Linux, and in
# CI, where the job `rust` runs the same commands on the pinned toolchain. Set CARGO_TARGET_DIR to keep builds out of the worktree.
# Where nix is there the whole test runs in scripts/dev/rust-shell.nix: hobnix-core refuses a SQLite with the WAL-reset bug, and the one
# of a distribution may have it (Debian's does).
if [ -z "${CI:-}${HOBNIX_RUST_SHELL:-}" ] && [ "$(uname -s)" = Linux ] && command -v nix-shell >/dev/null; then
  exec nix-shell "$(dirname "$0")/../scripts/dev/rust-shell.nix" --run "$(printf 'exec bash %q' "$0")"
fi
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
[ -z "${CI:-}" ] || { echo "  skip  CI runs these in the job rust"; exit 77; }
command -v cargo >/dev/null || { echo "  skip  cargo missing"; exit 77; }
[ "$(uname -s)" = Linux ] || { echo "  skip  needs Linux (WSL)"; exit 77; }
cd "$ROOT/rust" || exit 1
cargo_ok() {   # cargo_ok "what" args...: the last lines of the output on failure
  local what=$1; shift
  if cargo "$@" > "$WORK/cargo.log" 2>&1 </dev/null; then pass "$what"; else fail "$what: $(tail -n 8 "$WORK/cargo.log" | tr '\n' ' ')"; fi
}
cargo_ok "cargo fmt --check" fmt --check
cargo_ok "clippy, all targets and features, warnings are errors" clippy --locked --all-targets --all-features -- -D warnings
cargo_ok "tests, all features" test --locked --all-features
cargo_ok "tests of the SDK built alone" test --locked -p hobnix-pkg -p hobnix-pkg-command -p hobnix-pkg-service
# ADR 0039 rule 17: the contract types are plain data, hobnix-core pulls in no async runtime and no HTTP crate
if cargo tree --locked -p hobnix-core -e normal --prefix none --format '{p}' > "$WORK/tree.txt" 2>&1 </dev/null; then
  net=$(awk '{print $1}' "$WORK/tree.txt" | grep -xE 'tokio|hyper|axum|reqwest|h2' | sort -u | tr '\n' ' ')
  check_eq "hobnix-core has no tokio, hyper, axum, reqwest or h2" "" "$net"
else
  fail "cargo tree -p hobnix-core: $(tail -n 4 "$WORK/tree.txt" | tr '\n' ' ')"
fi
finish
