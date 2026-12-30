#!/usr/bin/env bash
# Openbox advertises its WM window before it starts managing new clients.
wait_for_fixture_desktop() {
  local i
  for i in {1..60}; do
    if xprop -root _NET_CLIENT_LIST | grep -q 'window id' && pactl info >/dev/null 2>&1; then
      return 0
    fi
    sleep .1
  done
  echo "Timed out waiting for Openbox's client list and PulseAudio" >&2
  return 1
}

start_fixture_desktop() {
  openbox >wm.log 2>&1 &
  pulseaudio -n --daemonize=no --exit-idle-time=-1 -L module-native-protocol-unix \
    -L 'module-null-sink sink_name=ol_qa' >pulse.log 2>&1 &
  wait_for_fixture_desktop
}

wait_for_desktop_control() {
  local binary=$1 pid=$2 deadline=$((SECONDS + $3)) response
  while (( SECONDS < deadline )); do
    kill -0 "$pid" || return 1
    if response=$(timeout 3 "$binary" ctl status --json 2>/dev/null); then
      python3 -c 'import json, sys; s=json.load(sys.stdin); assert s["ok"] and not s["headless"]' <<<"$response"
      return
    fi
    sleep .15
  done
  echo "Timed out waiting for the OpenLess desktop control socket" >&2
  return 1
}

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
