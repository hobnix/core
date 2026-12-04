#!/usr/bin/env bash
# job-bump.sh: _hs_job_bump (job.sh) as a program of its own: the change counter `reads:jobs-records` one up after a core job record was
# written, so that the web interface reads the records again. Best effort; HS_JOB_NOBUMP switches it off.
# Started by the system layer of hobnix-core (rust/hobnix-core/src/system/scripts.rs), which cannot source a library.
set -uo pipefail
# shellcheck source=scripts/lib/job.sh
. "$(dirname "$0")/job.sh"
_hs_job_bump
