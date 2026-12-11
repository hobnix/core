#!/usr/bin/env bash
# The core names the Nix unit of the failure push by text (ADR 0038 JR23, #1339): a rename of one without the other fails here.
set -uo pipefail
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
here=$(cd "$(dirname "$0")/.." && pwd)

check "configuration.nix defines hs-notify-failure@" grep -qF 'systemd.services."hs-notify-failure@"' "$here/configuration.nix"
check "the core starts hs-notify-failure@ on failure" grep -qF 'const FAILURE_PUSH: &str = "hs-notify-failure@";' \
  "$here/rust/hobnix-core/src/system/systemd/unit.rs"
# The success push runs notify.sh with these arguments (Scripts::notify): a change of the arguments fails here.
check "notify.sh takes the arguments the core passes" grep -qxF \
  '# args: [--dry-run] [--flush] [--category <name>] [--payload-file <file>] <title> <message> [priority]' "$here/scripts/notify.sh"

finish
