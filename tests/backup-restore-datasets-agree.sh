#!/usr/bin/env bash
# The plan of the share datasets of `hs backup restore --to /` (restore_make_datasets in scripts/backup.sh): the old Bash decision and the Rust one
# (`hobnix backup-restore datasets`) must give the same answer for a table of cases. Each case runs backup.sh twice on the same fixture, once with
# HOBNIX_BIN pointing nowhere (the Bash way back) and once with the real binary (HOBNIX_REAL_BIN; the `rust` job of CI sets it, without it only the Bash
# pass runs). Both runs must print the same text and make the same calls (zfs create, chown, restic restore) as the table says. Nothing is written but
# a throwaway folder: zfs, chown and restic are stand-ins that only record their calls. No root.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
export HS_PLAIN=1 HS_LANG=en HS_BACKUP_NO_MOUNT=1 TZ=UTC LC_ALL=C
unset HS_CALLER HS_BACKUP_YES HOBNIX_BIN
BULKD=$WORK/bulk
export HS_STATE_DIR=$WORK/state HS_BACKUP_REPO=$WORK/repo HS_BULK=$BULKD HS_BULK_TYPE_FILE=$WORK/bulk-type HS_AUDIT_OFF=1 HS_EXT_STATE_DIR=$WORK/ext HS_PRIVATE_DIR=$WORK/private
export CALLS=$WORK/calls DS=$WORK/datasets NAMES=$WORK/names
REAL_BIN=${HOBNIX_REAL_BIN:-}
[ -z "$REAL_BIN" ] || [ -x "$REAL_BIN" ] || { fail "HOBNIX_REAL_BIN is not executable: $REAL_BIN"; REAL_BIN=; }
mkdir -p "$WORK/bin"
# The stand-ins have the paths written in: the Rust program runs them with a cleared environment.
# restic ls prints the folder it is asked for and the names of $NAMES below it, after the line restic puts in front
cat > "$WORK/bin/restic" <<FAKE
#!/usr/bin/env bash
case "\$*" in
  *" ls "*) p=\${*: -1}; printf '%s\\n' "snapshot 1234abcd of [\$p] filtered by [\$p] at 2026-10-20 04:00:01 +0000 UTC):" "" "\$p"
            while IFS= read -r n; do printf '%s\\n' "\$p/\$n"; done < "$NAMES" ;;
  *restore*) echo "restore \$*" >> "$CALLS" ;;
esac
exit 0
FAKE
cat > "$WORK/bin/zfs" <<FAKE
#!/usr/bin/env bash
case "\$1" in
  list) grep -qxF "\${@: -1}" "$DS" ;;
  create) echo "create \$*" >> "$CALLS"; echo "\${@: -1}" >> "$DS" ;;
esac
FAKE
printf '#!/usr/bin/env bash\necho "chown $*" >> "%s"\n' "$CALLS" > "$WORK/bin/chown"
printf '#!/usr/bin/env bash\necho "chmod $*" >> "%s"\n' "$CALLS" > "$WORK/bin/chmod"
chmod +x "$WORK/bin"/*
export PATH=$WORK/bin:$PATH

# fresh: the folders and the lists of a case; the names the snapshot lists, the datasets that exist
fresh() {
  rm -rf "$WORK/state" "$BULKD" "$WORK/repo" "$HS_BULK_TYPE_FILE"
  mkdir -p "$WORK/state" "$WORK/repo" "$BULKD/shares/emptydir" "$BULKD/sensitive" "$BULKD/shares/full"
  : > "$WORK/repo/config"; echo pass > "$WORK/state/restic-password"; echo x > "$BULKD/shares/full/file"
  printf '%s\n' docs docs/a.txt old old.deleted-2026-01-01 lost+found global Shares HOMES printers sensitive full emptydir fine Mixed > "$NAMES"
  printf '%s\n' bulk/shares/fine > "$DS"
}
# run_pass <label> <hobnix>: the transcript of one restore (text and calls), the paths made stable
run_pass() {
  : > "$CALLS"; cp "$DS" "$WORK/ds.keep"
  HOBNIX_BIN=$2 HS_BACKUP_YES=1 bash "$SCRIPTS/backup.sh" restore latest "${CASE_PATH}" --tag "${CASE_TAG}" --to / > "$WORK/out.$1" 2>&1 < /dev/null || echo "rc=$?" >> "$WORK/out.$1"
  { sed "s#$WORK#<WORK>#g" "$WORK/out.$1"; echo "-- calls"; sed "s#$WORK#<WORK>#g" "$CALLS"; } > "$WORK/t.$1"
  cp "$WORK/ds.keep" "$DS"
}
# case_ok <name> <expected creates, space separated names or "-"> : both passes agree and create exactly these datasets (and `restore` ran once)
case_ok() {
  local name=$1 want=$2 got
  run_pass bash "$WORK/no-hobnix"
  got=$(grep '^create create -p ' "$CALLS" | sed 's/^create create -p //' | tr '\n' ' ' | sed 's/ $//')
  check_eq "$name: Bash creates" "${want/#-/}" "$got"
  check_eq "$name: restic restore ran once" "1" "$(grep -c '^restore' "$CALLS")"
  [ -z "$REAL_BIN" ] || {
    run_pass rust "$REAL_BIN"
    if cmp -s "$WORK/t.bash" "$WORK/t.rust"; then pass "$name: Rust and Bash print and do the same"
    else fail "$name: Rust differs from Bash"; diff "$WORK/t.bash" "$WORK/t.rust" | head -n 8; fi
  }
}

echo "-- the table"
CASE_TAG=shares
fresh; CASE_PATH=$BULKD/shares
case_ok "parent shares: reserved, deleted, existing, full and empty" "bulk/shares/docs bulk/shares/old bulk/shares/emptydir bulk/shares/Mixed"
fresh; CASE_PATH=$BULKD/shares/
case_ok "parent shares with a slash" "bulk/shares/docs bulk/shares/old bulk/shares/emptydir bulk/shares/Mixed"
fresh; CASE_PATH=$BULKD/sensitive
case_ok "parent sensitive" "bulk/sensitive/docs bulk/sensitive/old bulk/sensitive/full bulk/sensitive/emptydir bulk/sensitive/fine bulk/sensitive/Mixed"
fresh; CASE_PATH=$BULKD/shares/solo
case_ok "one share" "bulk/shares/solo"
fresh; CASE_PATH=$BULKD/shares/fine
case_ok "one share that exists" "-"
fresh; CASE_PATH=$BULKD/shares/full
case_ok "one share, a plain folder with files" "-"
fresh; CASE_PATH=$BULKD/shares/Global
case_ok "one share with a reserved name" "-"
fresh; CASE_PATH=$BULKD/shares/x.deleted-2026
case_ok "one share that is deleted" "-"
fresh; CASE_PATH=$BULKD/sensitive/vault
case_ok "one sensitive share" "bulk/sensitive/vault"
fresh; CASE_PATH=$BULKD/shares/solo/deeper
case_ok "a path below a share" "-"
fresh; CASE_PATH=$BULKD/other
case_ok "a path outside the share folders" "-"
fresh; CASE_PATH=/etc
case_ok "a path outside the bulk pool" "-"
fresh; CASE_PATH=$BULKD/shares; echo snapraid > "$HS_BULK_TYPE_FILE"
case_ok "snapraid" "-"
fresh; CASE_PATH=$BULKD/shares; echo zfs > "$HS_BULK_TYPE_FILE"
case_ok "layout file says zfs" "bulk/shares/docs bulk/shares/old bulk/shares/emptydir bulk/shares/Mixed"
fresh; CASE_PATH=$BULKD/shares; : > "$NAMES"
case_ok "nothing in the snapshot" "-"
CASE_TAG=host
fresh; CASE_PATH=$BULKD/shares
case_ok "another tag" "-"
finish
