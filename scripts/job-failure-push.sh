#!/usr/bin/env bash
# help: push the message for a failed job unit (hs-notify-failure@): a failed quick core job stays quiet while its starter has a web page open
# help.de: schickt die Nachricht für eine fehlgeschlagene Job-Einheit (hs-notify-failure@): ein kurzer Core-Job bleibt still, solange sein Starter die Weboberfläche offen hat
# args: <unit>
# ADR 0038 JR23 (#1339). Every other case pushes as before: a shell job, a job without details, a long or destructive job, a job a timer
# started, and anything that cannot be read. Only a quick core job that a person started pushes nothing while a web session of that person
# was seen in the last 60 seconds (sessions.json, HS_WEB_SESSION_FILE).
set -uo pipefail
dir=$(cd "$(dirname "$0")" && pwd)
unit=${1:-}
[ -n "$unit" ] || { printf 'usage: job-failure-push.sh <unit>\n' >&2; exit 1; }

# prints "quiet" or "push"; every doubt is "push"
verdict() {
  python3 -I - "$unit" "$dir/jobs.sh" <<'PY'
import json, os, subprocess, sys, time

unit = sys.argv[1]
jobs_sh = sys.argv[2]
jobs = os.environ.get("HS_JOBS_DIR") or "/var/lib/hs/jobs"
sessions = os.environ.get("HS_WEB_SESSION_FILE") or "/run/hs-web/sessions.json"
WINDOW = 60.0

def load(path):
    with open(path, encoding="utf-8") as handle:
        return json.load(handle)

def bare(name):
    return name.rsplit("\\", 1)[-1].lower()

try:
    job = unit[len("hs-job-"):] if unit.startswith("hs-job-") else ""
    if not job or "/" in job:
        raise ValueError("not a job unit")
    details = load(os.path.join(jobs, job + ".details"))
    if details.get("long") or details.get("destructive"):
        raise ValueError("long or destructive")
    # the record comes from jobs.sh (the file, or with historyStore history the row of history.db), not from the job folder
    answer = subprocess.run(["bash", jobs_sh, "--record", job], capture_output=True, text=True, timeout=20)
    if answer.returncode != 0:
        raise ValueError("no record")
    record = json.loads(answer.stdout)
    if record.get("source") != "web" and record.get("source") != "cli":
        raise ValueError("not started by a person")
    login = record.get("initiator") or ""
    if not login:
        raise ValueError("no initiator")
    now = time.time()
    for row in load(sessions).values():
        if bare(str(row.get("user", ""))) == bare(login) and 0 <= now - float(row.get("seen", 0)) <= WINDOW:
            print("quiet")
            sys.exit(0)
except Exception:
    pass
print("push")
PY
}

if [ "$(verdict)" = quiet ]; then
  exit 0
fi
bash "$dir/notify.sh" --category problem "$(hostname): $unit failed" \
  "The scheduled job $unit failed. Details: journalctl -u $unit" high
