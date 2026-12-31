# shellcheck shell=bash
# Helpers for the integration tests (tests/run.sh). They need root, loop devices and, for some
# tests, xfs, device-mapper (LUKS), restic, mergerfs. A test that cannot run on this machine
# says "skip"; in CI (REQUIRE_ALL=1) a skip counts as a failure, so nothing is silently untested.
# Reads (set by the test that sources this file): rc and out, the last command run (check_busy).
: "${rc:=}" "${out:=}"

T_PASS=0; T_FAIL=0; T_SKIP=0
ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
SCRIPTS=$ROOT/scripts
WORK=$(mktemp -d /tmp/hs-test.XXXXXX)
# mkloop runs in $(...), a subshell: what it creates is written to files, not to variables
LOOPS=$WORK/.loops
LINKS=$WORK/.links
# The disks of the array are mounted under /var/lib/hs/disks since the switch of ; these tests build their pools under /mnt/bulk (tests/bulkpath.sh and
# tests/bulk-switch.sh check the default).
export HS_DISKS_ROOT=${HS_DISKS_ROOT:-/mnt/bulk} HS_DETACHED_ROOT=${HS_DETACHED_ROOT:-/mnt/bulk}
# the instance locks (scripts/lib/ilock.sh) of a test never are the ones of the machine under /run/hs (hs update and hs rebuild take them)
export HS_ILOCK_DIR=${HS_ILOCK_DIR:-$WORK/run/lock}
# the job records of a test never are the ones of the machine under /var/lib/hs/jobs; a job starts only with its record (ADR 0038 JR20)
export HS_JOBS_DIR=${HS_JOBS_DIR:-$WORK/jobs}
# rebuild.sh asks the nix of the machine for its SQLite: a test never depends on that; the two tests of the check switch it on
export HS_SQLITE_CHECK=${HS_SQLITE_CHECK:-0}

pass() { T_PASS=$((T_PASS + 1)); echo "  ok    $*"; }
fail() { T_FAIL=$((T_FAIL + 1)); echo "  FAIL  $*"; }
skip() {
  if [ -n "${REQUIRE_ALL:-}" ]; then T_FAIL=$((T_FAIL + 1)); echo "  FAIL  (cannot be skipped in CI) $*"
  else T_SKIP=$((T_SKIP + 1)); echo "  skip  $*"; fi
}
# web_target: the server the web tests talk to, HS_WEB_TARGET = python (scripts/web-serve.py, the default) or rust (hobnix-web, #1430 step 5).
# Until hobnix-web serves the sign-in, rust is a failure and never a skip: a run that asks for it must not pass without it.
web_target() {
  case "${HS_WEB_TARGET:-python}" in
    python) return 0 ;;
    rust) fail "HS_WEB_TARGET=rust: hobnix-web does not serve these routes yet (#1430 step 5)"; return 1 ;;
    *) fail "HS_WEB_TARGET=$HS_WEB_TARGET: python or rust"; return 1 ;;
  esac
}
# free_port: prints a TCP port nobody listens on (asks the kernel for one). A test never hard-codes a port: two tests at the same time, or a
# leftover process, would make it fail for no reason.
free_port() { python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])'; }
check() {   # check "what" command...: passes when the command succeeds
  local what=$1; shift
  if "$@" >/dev/null 2>&1; then pass "$what"; else fail "$what"; fi
}
check_eq() {   # check_eq "what" expected actual
  if [ "$2" = "$3" ]; then pass "$1"; else fail "$1 (expected '$2', got '$3')"; fi
}
check_out() {   # check_out "what" regex command...: output of the command matches
  local what=$1 re=$2 out; shift 2
  out=$("$@" 2>&1 || true)
  if grep -Eq "$re" <<<"$out"; then pass "$what"; else fail "$what (no '$re' in: $(head -c 300 <<<"$out" | tr '\n' ' '))"; fi
}

check_match() {   # check_match "what" regex text: the text matches the extended regex
  if grep -Eq "$2" <<<"$3"; then pass "$1"; else fail "$1 (no '$2' in: $(head -c 300 <<<"$3" | tr '
' ' '))"; fi
}

# Mounts the tests make (the pool, the data disks, /bulk). A leftover one of an earlier test or of the machine itself is in the way.
# mountpoint(1) cannot be used for this: on a dead FUSE mount (mergerfs gone) it says "not a mountpoint" and mkdir says "File exists".
test_mounts() { awk '$5 ~ /^(\/bulk|\/mnt\/bulk|\/var\/lib\/hs\/disks)(\/|$)/ { print $5 }' /proc/self/mountinfo | sort -ru; }
# cleanup unmounts these paths only for a test that passed need_root and found them free at its start. A test without need_root, or a
# machine where they are in use (a real pool), never gets them unmounted by the EXIT trap.
POOL_MOUNTS_OURS=false
need_root() {
  [ "$(id -u)" -eq 0 ] || { echo "The integration tests need root (loop devices, mounts)."; exit 2; }
  local left
  left=$(test_mounts | tr '\n' ' ')
  if [ -n "$left" ]; then
    echo "  FAIL  these paths are mounted and the test needs them free: $left"
    echo "        Never run the root tests on a machine with a real pool: use a throwaway VM. If an earlier test left them in a test VM,"
    echo "        unmount them there (umount -l, deepest first) and run the test again. Nothing was unmounted."
    exit 1
  fi
  POOL_MOUNTS_OURS=true
}
have() { command -v "$1" >/dev/null 2>&1; }
# for a test of hs update or hs rebuild where flock is missing (Git Bash): a stand-in that grants the instance locks only, as lib/ilock.sh
# asks for them. For any other lock it answers as a host without flock does, and finish fails: a case that needs such a lock, granted or
# refused, belongs behind real_flock. The exclusion is tested with the real one (tests/instance-lock-update.sh, Linux only).
flock_standin() {
  have flock && return 0
  flock_standin_write "$WORK/noflock/flock"
  export PATH="$WORK/noflock:$PATH"
}
flock_standin_write() {   # flock_standin_write <file>: the stand-in as a program; what it did not grant goes to refused.log beside it
  mkdir -p "${1%/*}"
  cat > "$1" <<'STANDIN'
#!/usr/bin/env bash
if [ $# -eq 3 ] && [ "$1" = -n ] && [[ $2 = -[sx] ]] && [[ $3 =~ ^[0-9]+$ ]]; then
  for file in "${HS_ILOCK_DIR:?}/instance-all" "$HS_ILOCK_DIR"/instance/*; do
    [ ! "/proc/self/fd/$3" -ef "$file" ] || exit 0
  done
fi
echo "flock $*" >>"${0%/*}/refused.log"
echo "flock: command not found (the stand-in of tests/lib.sh grants instance locks only)" >&2
exit 127
STANDIN
  chmod +x "$1"
}
# fake_incus <file>: writes a fake incus whose body is read from stdin (without a #! line). It starts with tests/lib-incus-guard.sh, which
# refuses a change of an instance that did not come through `ict`; finish fails when one was refused.
fake_incus() {   # the system's mkdir, cat and chmod: some tests put stand-ins of those on the PATH
  command -p mkdir -p "${1%/*}"
  { printf '#!/usr/bin/env bash\nincus_guard_log=%q\n. %q "$@"\n' "$WORK/incus-refused.log" "$ROOT/tests/lib-incus-guard.sh"; command -p cat; } > "$1"
  command -p chmod +x "$1"
}
# real_flock: the cases where one command has to exclude another need the real one (Linux)
real_flock() { have flock && [ -r /proc/self/fdinfo/0 ] && [ ! -e "$WORK/noflock/flock" ]; }
# hold_instance: another command, a job, holds the lock of the instance web until release_instance (at most 50 s). A refusal names it:
HOLDER_BUSY_JOB="'web' is being changed by manage-ct\.sh \(job hs-job-ct-web-101010\); try again when it is done\."
HOLDER_BUSY=$HOLDER_BUSY_JOB
hold_instance() {   # hold_instance [name]: web unless named
  rm -f "$WORK/holder.ready"; : > "$WORK/holder.keep"
  HS_JOB_UNIT=hs-job-ct-web-101010 timeout 60 bash -c '. "$1/lib/ilock.sh"; ilock_what="manage-ct.sh"; ilock_hold "$3"; : >"$2/holder.ready"
    for _ in {1..500}; do [ -e "$2/holder.keep" ] || break; sleep 0.1; done' holder.sh "$SCRIPTS" "$WORK" "${1:-web}" >"$WORK/holder.out" 2>&1 &
  HOLDER=$!
  local _i
  for _i in {1..100}; do [ ! -e "$WORK/holder.ready" ] || return 0; sleep 0.1; done
  fail "the holder did not start: $(cat "$WORK/holder.out")"
}
release_instance() { rm -f "$WORK/holder.keep"; wait "$HOLDER" 2>/dev/null || true; HOLDER_BUSY=$HOLDER_BUSY_JOB; }
# hold_recipe [name]: the same with a real recipe as the holder (ADR 0038 JR24 and JR25): a recipe "demo" took the instance in a change
# helper of scripts/recipes/_lib.sh and now waits at a question (at most 50 s) until release_instance. Until then HOLDER_BUSY is the
# refusal that names this install, so check_busy serves both holders. Needs the real flock.
hold_recipe() {   # hold_recipe [name]
  local name=${1:-web} dir=$WORK/hold-recipe   # not $WORK/recipe: some tests have a stand-in file of that name
  rm -f "$WORK/holder.ready"; : > "$WORK/holder.keep"
  mkdir -p "$dir/demo" "$dir/bin" "$dir/state"
  fake_incus "$dir/bin/incus" <<<'exit 0'
  cat > "$dir/demo/run.sh" <<'RECIPE'
# recipe: Demo: holds an instance at a question
set -euo pipefail
scripts=$1; work=$2; ct=$3; state=$work/hold-recipe/state
. "$scripts/recipes/_lib.sh"
interactive() { return 0; }
ask_q() {
  : > "$work/holder.ready"
  for _ in {1..500}; do [ -e "$work/holder.keep" ] || break; sleep 0.1; done
  printf 'yes'
}
wait_internet "$ct"
setting HOLD "A question of the demo recipe" yes
RECIPE
  env -u HS_ILOCK_HELD -u HS_JOB_ID PATH="$dir/bin:$PATH" HS_PLAIN=1 HS_LANG=en RECIPE_ASK=1 HS_JOB_UNIT=hs-job-recipe-demo-101010 \
    timeout 60 bash "$dir/demo/run.sh" "$SCRIPTS" "$WORK" "$name" >"$WORK/holder.out" 2>&1 &
  HOLDER=$!
  HOLDER_BUSY="'$name' is being changed by install of demo \(job hs-job-recipe-demo-101010\); try again when it is done\."
  local _i
  for _i in {1..100}; do [ ! -e "$WORK/holder.ready" ] || return 0; sleep 0.1; done
  fail "the recipe did not reach its question: $(cat "$WORK/holder.out")"
}
# instances_free: nobody holds an instance lock now
instances_free() { [ ! -e "$HS_ILOCK_DIR/instance-all" ] || flock -n -x "$HS_ILOCK_DIR/instance-all" true; }
# check_busy "what": the last command (rc, out) refused as a sys command does while hold_instance holds
check_busy() {
  if [ "$rc" = 1 ] && grep -qx "code	instance.busy" <<<"$out" && grep -qx "status	refused" <<<"$out" && grep -Eq "^reason	$HOLDER_BUSY\$" <<<"$out"
  then pass "$1"; else fail "$1 (rc $rc: $(head -c 300 <<<"$out" | tr '
' ' '))"; fi
}

mkloop() {   # mkloop <name> <size> -> device; /dev/disk/by-id/ata-TEST_<name> points at it
  local img=$WORK/$1.img dev
  truncate -s "$2" "$img"
  dev=$(losetup -f --show "$img")
  echo "$dev" >> "$LOOPS"
  mkdir -p /dev/disk/by-id
  ln -sf "$dev" "/dev/disk/by-id/ata-TEST_$1"
  echo "/dev/disk/by-id/ata-TEST_$1" >> "$LINKS"
  echo "$dev"
}

fs_works() {   # fs_works xfs|btrfs|ext4: can this kernel mount it?
  local dev m
  have "mkfs.$1" || return 1
  dev=$(mkloop "probe-$1" 300M)
  case "$1" in xfs) mkfs.xfs -q -f "$dev" ;; btrfs) mkfs.btrfs -q -f "$dev" ;; *) mkfs.ext4 -q -F "$dev" ;; esac >/dev/null 2>&1 || return 1
  m=$WORK/probe-mnt-$1; mkdir -p "$m"
  mount "$dev" "$m" 2>/dev/null || return 1
  umount "$m"
}
dm_works() {   # device-mapper / dm-crypt usable?
  local dev
  have cryptsetup || return 1
  dev=$(mkloop probe-luks 64M)
  printf x | cryptsetup luksFormat --batch-mode --type luks2 --pbkdf pbkdf2 --pbkdf-force-iterations 1000 --key-file - "$dev" >/dev/null 2>&1 || return 1
  printf x | cryptsetup open --key-file - "$dev" hs-probe >/dev/null 2>&1 || return 1
  cryptsetup close hs-probe
}

cleanup() {
  local m d
  for m in $(findmnt -rn -o TARGET | grep "^$WORK" | sort -r); do umount -l "$m" 2>/dev/null || true; done
  if $POOL_MOUNTS_OURS; then   # every mount of the pool, deepest first; a mount can be stacked, so look again until it is gone
    for _ in 1 2 3; do
      for m in $(test_mounts); do umount -l "$m" 2>/dev/null || true; done
      [ -z "$(test_mounts)" ] && break
    done
  fi
  for d in /dev/mapper/hs-*; do [ -e "$d" ] && cryptsetup close "$(basename "$d")" 2>/dev/null; done
  [ ! -f "$LOOPS" ] || while read -r d; do [ -n "$d" ] && losetup -d "$d" 2>/dev/null; done < "$LOOPS"
  [ ! -f "$LINKS" ] || while read -r d; do [ -n "$d" ] && rm -f "$d"; done < "$LINKS"
  rm -rf "${WORK:?}"
}
trap cleanup EXIT

# A service now starts through `systemd-run` (a confined transient unit, ext_service.py confined_program): a test that runs `svc-run` uses this shim
# (it runs what follows `--`), a fake systemctl and a key copy folder of its own. CI has no systemd-run.
fake_service_systemd() {
  printf '#!/usr/bin/env bash\nwhile [ "$1" != -- ]; do shift; done; shift\nexec "$@"\n' > "$WORK/systemd-run"; chmod +x "$WORK/systemd-run"
  printf '#!/usr/bin/env bash\nexit 0\n' > "$WORK/systemctl0"; chmod +x "$WORK/systemctl0"
  export HS_SYSTEMD_RUN=$WORK/systemd-run HS_SYSTEMCTL=$WORK/systemctl0 HS_CRED_DIR=$WORK/cred
  # the bridge prepares the state folder of the service (ext_state.py): never the real /var/lib
  export HS_STATE_DIR=${HS_STATE_DIR:-$WORK/hsroot} HS_EXT_STATE_DIR=$WORK/hsext HS_PRIVATE_DIR=$WORK/hsprivate
  mkdir -p "$HS_STATE_DIR"
}

finish() {
  [ ! -s "$WORK/noflock/refused.log" ] ||
    fail "a lock the flock stand-in does not grant was asked for ($(head -n1 "$WORK/noflock/refused.log")): that case needs the real flock (real_flock)"
  [ ! -s "$WORK/incus-refused.log" ] ||
    fail "a fake incus refused a change of an instance that did not come through ict: $(sort -u "$WORK/incus-refused.log" | head -n3 | paste -sd ';' -)"
  echo "  -> $T_PASS ok, $T_FAIL failed, $T_SKIP skipped"
  [ "$T_FAIL" -eq 0 ]
}

# Ctrl-C as a terminal sends it: SIGINT to the whole process group of the command, once <file> is there. Prints the exit code (-2 = ended by
# SIGINT). (A command a test starts in the background ignores SIGINT: python starts it in a session of its own with the signal as usual.)
ctrl_c() {   # ctrl_c <file> <command...>
  timeout 60 python3 - "$@" <<'PY'
import os, signal, subprocess, sys, time
p = subprocess.Popen(sys.argv[2:], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                     start_new_session=True, preexec_fn=lambda: signal.signal(signal.SIGINT, signal.SIG_DFL))
for _ in range(300):
    if os.path.exists(sys.argv[1]) and os.path.getsize(sys.argv[1]):
        break
    time.sleep(0.1)
os.killpg(p.pid, signal.SIGINT)
try:
    print(p.wait(timeout=20))
except subprocess.TimeoutExpired:
    os.killpg(p.pid, signal.SIGKILL)
    print("still running")
PY
}
gone() {   # gone <file of process ids>: none of them runs any more (a zombie counts as gone)
  local p
  for p in $(cat "$1"); do
    for _ in 1 2 3 4 5 6 7 8 9 10; do
      case "$(ps -o stat= -p "$p" 2>/dev/null)" in ""|Z*) continue 2 ;; esac
      sleep 0.2
    done
    return 1
  done
}
