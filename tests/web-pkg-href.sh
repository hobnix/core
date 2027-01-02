#!/usr/bin/env bash
# A link in a table column of a package page (hobnix/core#2010): only https:// and paths on this server become a link, run with node.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
if ! command -v node >/dev/null 2>&1; then skip "node is not installed"; finish; exit 0; fi
node "$SCRIPTS/../tests/web-pkg-href.mjs"
rc=$?
check_eq "the column link web tests pass" 0 "$rc"
finish
