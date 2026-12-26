#!/usr/bin/env bash
# Recursive XQueryTree searches can abort on an unrelated popup that closes
# during enumeration. Check only Openbox's managed clients and require the
# exact title and a mapped window. Never retry a keystroke or insertion.
mapped_client() {
  local title=$1 deadline=$((SECONDS + $2)) list xid number name info
  while (( SECONDS < deadline )); do
    list=$(xprop -root _NET_CLIENT_LIST)
    for xid in ${list//,/ }; do
      [[ "$xid" =~ ^0x[0-9a-fA-F]+$ ]] || continue
      printf -v number '%d' "$xid"
      name=$(xdotool getwindowname "$number" 2>/dev/null) || continue
      [[ "$name" == "$title" ]] || continue
      info=$(LC_ALL=C xwininfo -id "$number" 2>/dev/null) || continue
      if [[ "$info" == *"Map State: IsViewable"* ]]; then
        printf '%s\n' "$number"
        return 0
      fi
    done
    sleep .05
  done
  printf 'No mapped client with title %s\n' "$title" >&2
  return 1
}

# Negative checks include unmanaged windows. An X error cannot prove absence.
assert_main_hidden() {
  local result status
  if result=$(xdotool search --onlyvisible --name '^OpenLess$' 2>&1); then
    echo 'Unexpected visible OpenLess main window' >&2
    return 1
  else
    status=$?
    if [[ $status != 1 || -n "$result" ]]; then
      printf 'Cannot confirm main window closure (status %d): %s\n' "$status" "$result" >&2
      return 1
    fi
  fi
}
