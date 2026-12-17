# shellcheck shell=bash
# A provider (scripts/notify/<provider>.sh) gets the settings of its channel as CH_<key>. `hs sys notify` of the Rust core must not put a
# secret into the environment of a program (ADR 0036 SA6, ADR 0044 H7), so it starts the provider with HS_CHANNEL_STDIN=1 and the settings as
# key=value lines on stdin. This file, sourced first by every provider, turns those lines into the same CH_<key> variables, not exported:
# a program the provider starts does not inherit them. Without HS_CHANNEL_STDIN nothing happens and the environment is read as before.
if [ "${HS_CHANNEL_STDIN:-}" = 1 ]; then
  while IFS= read -r _chan_line || [ -n "$_chan_line" ]; do
    [[ "$_chan_line" == *=* ]] || continue
    _chan_key=${_chan_line%%=*}
    [[ "$_chan_key" =~ ^[A-Za-z][A-Za-z0-9_]*$ ]] || continue
    printf -v "CH_$_chan_key" '%s' "${_chan_line#*=}"
  done
  unset _chan_line _chan_key
fi
