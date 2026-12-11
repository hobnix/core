#!/usr/bin/env bash
# The allowlists READS and CHANGES twice, in scripts/web-serve.py and in hobnix-core (rust/hobnix-core/src/api/allow, #1431): the same entries,
# tiers and sys-roles rows (tests/web-allow-parity-test.py), and the same answer to every probe request (the Rust test with HOBNIX_ALLOW_PROBES;
# needs cargo on Linux, in scripts/dev/rust-shell.nix where nix is there). The drift guard while both ship; deleted with the Python lists.
if [ -z "${CI:-}${HOBNIX_RUST_SHELL:-}" ] && [ "$(uname -s)" = Linux ] && command -v nix-shell >/dev/null; then
  exec nix-shell "$(dirname "$0")/../scripts/dev/rust-shell.nix" --run "$(printf 'exec bash %q' "$0")"
fi
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
if ! have python3; then skip "python3 missing"; finish; exit 0; fi
PT=$ROOT/tests/web-allow-parity-test.py
echo "-- the same entries in Python and Rust"
if out=$(python3 -I "$PT" 2>&1); then pass "allowlist data ($(grep -E '^Ran ' <<<"$out"))"; else fail "allowlist data: $(tail -n 25 <<<"$out")"; fi

echo "-- the same answers to the probe requests"
if ! have cargo || [ "$(uname -s)" != Linux ]; then
  skip "cargo on Linux missing"
else
  python3 -I "$PT" --probes "$WORK/probes.json"
  if (cd "$ROOT/rust" && HOBNIX_ALLOW_PROBES="$WORK/probes.json" cargo test --locked -p hobnix-core --lib api::allow::tests::the_answers_of_web_serve_py_are_the_same \
      > "$WORK/cargo.log" 2>&1 </dev/null); then
    pass "Rust answers every probe as web-serve.py"
  else
    fail "probes: $(grep -A 22 'these differ' "$WORK/cargo.log" | head -n 22 || tail -n 8 "$WORK/cargo.log")"
  fi
fi
finish
