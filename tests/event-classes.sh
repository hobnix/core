#!/usr/bin/env bash
# scripts/lib/event-classes.tsv: the class of the core kinds that history.db keeps for years (important) or for a week (ephemeral); every
# other kind is `normal`. The file must say what the plan says: every kind of level error is important, only known kinds are listed, a kind
# once, a class that exists. No root.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
classes=$SCRIPTS/lib/event-classes.tsv
kinds=$SCRIPTS/lib/event-kinds.tsv
rows() { grep -v -e '^#' -e '^$' "$classes"; }
listed=$(rows | cut -f1)

check_eq "every row has a kind and a class" "0" "$(rows | awk -F'\t' 'NF != 2 || $1 == "" || $2 == "" {n++} END {print n + 0}')"
check_eq "a class is important or ephemeral" "0" "$(rows | awk -F'\t' '$2 != "important" && $2 != "ephemeral" {n++} END {print n + 0}')"
check_eq "a kind is listed once" "" "$(sort <<<"$listed" | uniq -d)"
unknown=$(comm -23 <(sort <<<"$listed") <(grep -v -e '^#' -e '^$' "$kinds" | cut -f1 | sort))
check_eq "only kinds of event-kinds.tsv are listed" "" "$unknown"
errors=$(grep -v -e '^#' -e '^$' "$kinds" | awk -F'\t' '$2 == "error" {print $1}' | sort)
missing=$(comm -23 <(sort <<<"$errors") <(rows | awk -F'\t' '$2 == "important" {print $1}' | sort))
check_eq "every kind of level error is important" "" "$missing"
check_eq "audit events are important (they count as security events)" "2" "$(rows | grep -c '^audit\.')"
finish
