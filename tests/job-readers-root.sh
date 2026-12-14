#!/usr/bin/env bash
# ADR 0043 S3: history.db is root-only (mode 0600), so every reader of job records must run as root or ask the core. This checks the
# four ways a reader can go wrong: `hs` itself (every command but help, motd, registry, complete runs as root), the unprivileged web
# process hobnix-web (it must not open the job folder or history.db itself), and the one command that runs without root (motd).
# No root needed.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
root=$(cd "$SCRIPTS/.." && pwd)

# 1. hs re-runs itself under sudo unless the word is on the short list of read-only forms; `sys jobs ...` is not on it
before_root=$(sed -n '1,/id -u/p' "$root/hs-command.nix")
exempt=$(grep -c 'exec bash' <<<"$before_root")
check_eq "hs-command.nix has only three forms that run without root (help, motd, sys registry|complete|motd)" "3" "$exempt"
check_eq "and none of them is a jobs command" "0" "$(grep -c 'jobs' <<<"$before_root")"
check_eq "the rest goes through sudo when the caller is not root" "1" "$(grep -c 'exec sudo env' "$root/hs-command.nix")"

# 2. hobnix-web runs as an unprivileged user: its code does not open the job folder or history.db for job records
web=$root/rust/hobnix-daemon/src
hits=$(grep -rln -e 'HS_JOBS_DIR' -e 'jobs::Store' -e 'job_record' -e 'var/lib/hs/jobs' -e 'job-records' "$web/web" "$web/web.rs" 2>/dev/null | grep -v '/tests\?\.rs$' || true)
check_eq "the code of hobnix-web does not read job records itself" "" "$hits"
check_eq "hobnix-web is the unprivileged unit" "1" "$(grep -c 'User = "hobnix-web"' "$root/web-units.nix")"

# 3. the command that needs no root does not read the job folder
check_eq "hs motd does not read job records" "0" "$(grep -c -e 'jobs/' -e 'job-record' "$SCRIPTS/motd.sh")"

# 4. scripts that read job records do it through jobs.sh (the core), never by opening the files (ADR 0043 S2)
opens=$(cd "$SCRIPTS" && grep -ln -e 'glob.*jobs.*\.json' -e 'job-record\.py get' -e 'job-records\.py' *.sh | grep -v -x -e jobs.sh -e job-reconcile.sh || true)
check_eq "no script outside jobs.sh and the reconcile opens job record files" "" "$opens"
finish
