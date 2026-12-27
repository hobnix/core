#!/usr/bin/env bash
# The providers of the notification channels read the settings of a channel from CH_<key> in the environment (notify.sh, as before) or, with
# HS_CHANNEL_STDIN=1, as key=value lines on stdin (the Rust core, which must not put a secret into an environment: scripts/lib/channel-stdin.sh).
# Both ways give the same answer for every provider and every word that needs no network: stdout, error output and exit code. No root needed.
# shellcheck source=tests/lib.sh
. "$(dirname "$0")/lib.sh"
export HS_LANG=en HS_PLAIN=1 LC_ALL=C
unset HS_CHANNEL_STDIN
P=$SCRIPTS/notify

same() {   # same <what> <provider> <word> <key=value>...: the environment way, then the stdin way
  local what=$1 provider=$2 word=$3 rc_env rc_in; shift 3
  local envs=() lines="" kv
  for kv in "$@"; do envs+=("CH_$kv"); lines+="$kv"$'\n'; done
  env "${envs[@]}" bash "$P/$provider.sh" "$word" >"$WORK/e.out" 2>"$WORK/e.err" </dev/null; rc_env=$?
  printf '%s' "$lines" | env HS_CHANNEL_STDIN=1 bash "$P/$provider.sh" "$word" >"$WORK/s.out" 2>"$WORK/s.err"; rc_in=$?
  if cmp -s "$WORK/e.out" "$WORK/s.out" && cmp -s "$WORK/e.err" "$WORK/s.err" && [ "$rc_env" = "$rc_in" ]; then pass "same: $what"
  else fail "differs: $what: env rc $rc_env $(cat -A "$WORK/e.out" "$WORK/e.err" | head -c 300) | stdin rc $rc_in $(cat -A "$WORK/s.out" "$WORK/s.err" | head -c 300)"; fi
}

echo "-- ntfy"
for w in fields caps check where; do
  same "ntfy $w, no url" ntfy "$w"
  same "ntfy $w, a good url" ntfy "$w" url=https://ntfy.example.org/topic-abc
  same "ntfy $w, a local url" ntfy "$w" url=http://192.168.1.5:8080/t
  same "ntfy $w, a bad url" ntfy "$w" "url=ftp://x" 
  same "ntfy $w, a url with an equals sign" ntfy "$w" "url=https://x.example.com/t?a=b=c"
done
echo "-- email"
for w in fields caps check where; do
  same "email $w, nothing set" email "$w"
  same "email $w, a good setting" email "$w" host=smtp.example.org port=587 security=starttls user=me password=pw from=a@example.org to=c@example.org
  same "email $w, a local host without login" email "$w" host=mail.lan security=none from=a@example.org to=c@example.org
  same "email $w, a bad host" email "$w" 'host=bad host' from=a@example.org to=c@example.org
  same "email $w, a user without a password" email "$w" host=smtp.example.org user=me from=a@example.org to=c@example.org
  same "email $w, a quote in the password" email "$w" host=smtp.example.org user=me 'password=a"b' from=a@example.org to=c@example.org
  same "email $w, a password with equals signs and spaces" email "$w" host=smtp.example.org user=me 'password=a = b=c' from=a@example.org to=c@example.org
done
echo "-- matrix"
for w in fields caps check where; do
  same "matrix $w, no url" matrix "$w"
  same "matrix $w, a url" matrix "$w" url=https://hook.example.org/x
done

echo "-- the stdin way takes only what looks like a setting, and exports nothing"
printf '%s\n' 'url=https://x.example.org/t' 'not a line' '1bad=x' 'bad-key=y' 'also=fine' > "$WORK/in"
cat > "$WORK/probe.sh" <<PROBE
#!/usr/bin/env bash
. "$SCRIPTS/lib/channel-stdin.sh"
printf 'url=[%s] also=[%s] bad=[%s] 1bad=[%s]\n' "\${CH_url:-}" "\${CH_also:-}" "\${CH_bad_key:-}\${CH_bad:-}" "\${CH_1bad:-}"
env | grep -c '^CH_' || true
PROBE
check_eq "keys that are not names are skipped, the others are set" $'url=[https://x.example.org/t] also=[fine] bad=[] 1bad=[]\n0' "$(HS_CHANNEL_STDIN=1 bash "$WORK/probe.sh" < "$WORK/in")"
check_eq "without the marker the input is not read" $'url=[] also=[] bad=[] 1bad=[]\n0' "$(bash "$WORK/probe.sh" < "$WORK/in")"
check_eq "the environment way still works" $'url=[e] also=[] bad=[] 1bad=[]\n1' "$(CH_url=e bash "$WORK/probe.sh" < "$WORK/in")"
check_eq "a last line without a newline counts" "url=[x]" "$(printf 'url=x' | HS_CHANNEL_STDIN=1 bash "$WORK/probe.sh" | sed -n '1s/ also.*//p')"
finish
