#!/bin/sh
# Run `lx check` and emit compact one-line diagnostics for Winc's problem matcher.
set -u

out=$(mktemp "${TMPDIR:-/tmp}/lx-check.XXXXXX") || exit 1
trap 'rm -f "$out"' EXIT HUP INT TERM

lx check "$@" >"$out" 2>&1
rc=$?

awk '
/^(error|warning)\[LX[0-9]+\]:/ { msg = $0; next }
/^[[:space:]]*--> / {
  loc = $2
  if (msg != "") {
    printf "%s: %s\n", loc, msg
    msg = ""
  }
  next
}
/^[[:space:]]*\|/ { next }
/^[0-9]+[[:space:]]*\|/ { next }
/^[[:space:]]*$/ { next }
{ print }
' "$out"

exit "$rc"