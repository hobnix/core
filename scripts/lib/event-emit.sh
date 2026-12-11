#!/usr/bin/env bash
# event-emit.sh <source.kind> <subject> [text] [--level L] [--payload JSON]: event_emit (event.sh) as a program of its own.
# Started by the system layer of hobnix-core (rust/hobnix-core/src/system/scripts.rs), which cannot source a library.
set -euo pipefail
# shellcheck source=scripts/lib/event.sh
. "$(dirname "$0")/event.sh"
event_emit "$@"
