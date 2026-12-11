#!/usr/bin/env bash
# job-start.sh <slug> <description> -- <command...>: hs_job (job.sh) as a program of its own; prints the unit name.
# Started by the system layer of hobnix-core (rust/hobnix-core/src/system/scripts.rs), which cannot source a library.
set -uo pipefail
# shellcheck source=scripts/lib/job.sh
. "$(dirname "$0")/job.sh" || exit 1
hs_job "$@"
