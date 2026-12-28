#!/usr/bin/env bash
# Requires Xvfb, openbox, xdotool, xmessage, xprop and the debug desktop binary.
# Use no host input devices, session bus, audio hardware or persistent settings.
set -euo pipefail
app=$(realpath "$1")
window_helpers=$(realpath "$(dirname "$0")/x11-fixture-windows.sh")
test -x "$app"
sandbox=$(mktemp -d)
trap 'rm -rf -- "$sandbox"' EXIT
env -i PATH="$PATH" HOME="$sandbox" XDG_RUNTIME_DIR="$sandbox" \
  OPENLESS_DATA_DIR="$sandbox/data" PULSE_SERVER="unix:$sandbox/pulse/native" \
  LANG=C.UTF-8 LC_ALL=C.UTF-8 ALSA_CONFIG_PATH=/dev/null \
  dbus-run-session -- xvfb-run -a -s '-screen 0 1440x990x24' \
  bash -euo pipefail -s -- "$app" "$window_helpers" <<'TEST'
cd "$HOME"
app=$1
source "$2"
trap 'printf "Launch fixture failed at session line %d (exit %d)\n" "$LINENO" "$?" >&2' ERR
mkdir -m 700 pulse
cleanup() {
  result=$?
  if (( result )); then
    tail -n 15 app.log focus.log pulse.log wm.log 2>/dev/null || true
    xwininfo -root -tree || true
  fi
  for child in $(jobs -pr); do kill "$child" 2>/dev/null || true; done
}
trap cleanup EXIT
openbox >wm.log 2>&1 &
pulseaudio -n --daemonize=no --exit-idle-time=-1 -L module-native-protocol-unix \
  -L 'module-null-sink sink_name=ol_qa' >pulse.log 2>&1 &
for i in {1..60}; do
  if xprop -root _NET_SUPPORTING_WM_CHECK | grep -q 'window id' && pactl info >/dev/null 2>&1; then break; fi
  sleep .1
done
xmessage -title 'Editor fixture' 'Keep focus here' >/dev/null 2>&1 &
editor=$(mapped_client 'Editor fixture' 10)
timeout 5 xdotool windowactivate --sync "$editor"
check_focus() {
  test "$(xdotool getactivewindow)" = "$editor"
  assert_main_hidden
  # Detect even temporary activation before focus has returned to the editor.
  if grep -vF "$(printf '0x%x' "$editor")" focus.log | grep -q 'window id'; then
    cat focus.log
    return 1
  fi
}
track_focus() {
  stdbuf -oL xprop -spy -root _NET_ACTIVE_WINDOW >focus.log &
  watcher=$!
  for i in {1..50}; do test -s focus.log && return; sleep .02; done
  return 1
}
# Cancelling before a primary owns the instance must not start GPUI, a
# background service or the keyboard hooks. No display or microphone is needed.
timeout 5 env -u DISPLAY "$app" --cancel-dictation
if timeout 5 env -u DISPLAY "$app" --toggle-qa >qa.log 2>&1; then
  echo "unsupported voice question reported success" >&2
  exit 1
else
  test "$?" = 2
  grep -q 'Voice questions are unavailable' qa.log
fi
track_focus
OPENLESS_PREVIEW_CAPSULE=classic "$app" --toggle-dictation >app.log 2>&1 &
pid=$!
for i in {1..100}; do
  kill -0 "$pid"
  if timeout 3 "$app" ctl status --json >status.json 2>/dev/null; then break; fi
  sleep .15
done
python3 -c 'import json; s=json.load(open("status.json")); assert s["ok"] and not s["headless"]'
sleep 1
check_focus
timeout 6 "$app" --cancel-dictation
sleep .4
check_focus
kill "$watcher"
wait "$watcher" || true
timeout 6 "$app" --frontend=auto
main=$(mapped_client 'OpenLess' 20)
# A visible mapped window may not yet be managed. Do not send the WM
# close gesture until Openbox has announced it and GPUI handles deletion.
for i in {1..80}; do
  if xprop -root _NET_CLIENT_LIST | grep -qF "$(printf '0x%x' "$main")" &&
     xprop -id "$main" WM_PROTOCOLS | grep -q WM_DELETE_WINDOW; then break; fi
  sleep .05
done
xprop -root _NET_CLIENT_LIST | grep -qF "$(printf '0x%x' "$main")"
xprop -id "$main" WM_PROTOCOLS | grep -q WM_DELETE_WINDOW
timeout 5 xdotool windowactivate --sync "$main"
# The active-window hint can precede the keyboard focus handoff.
for i in {1..100}; do
  if test "$(xdotool getwindowfocus)" = "$main" &&
     xprop -id "$main" WM_STATE | grep -q 'Normal'; then break; fi
  sleep .05
done
test "$(xdotool getactivewindow)" = "$main"
test "$(xdotool getwindowfocus)" = "$main"
xdotool key --clearmodifiers --delay 65 alt+F4
for i in {1..60}; do
  xdotool search --onlyvisible --name '^OpenLess$' >/dev/null || break
  sleep .1
done
assert_main_hidden
timeout 5 xdotool windowactivate --sync "$editor"
track_focus
for intent in --toggle-dictation --cancel-dictation; do
  timeout 6 "$app" "$intent"
  sleep .35
  check_focus
done
kill "$watcher"
wait "$watcher" || true
timeout 6 "$app" --frontend=auto
mapped_client 'OpenLess' 12
timeout 6 "$app" ctl quit
wait "$pid"
echo 'PASS cold and forwarded CLI focus, explicit main window, close, reopen and exit'
TEST
