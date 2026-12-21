#!/usr/bin/env bash
# Exercise the installed CLI or a locally built binary. Use a private PulseAudio
# daemon with no hardware discovery, an empty HOME and an isolated D-Bus.
set -euo pipefail
cli=$(realpath "$1")
test -x "$cli"
sandbox=$(mktemp -d)
trap 'rm -rf -- "$sandbox"' EXIT
env -i PATH="$PATH" HOME="$sandbox" XDG_RUNTIME_DIR="$sandbox" \
  OPENLESS_DATA_DIR="$sandbox/data" PULSE_SERVER="unix:$sandbox/pulse/native" \
  LANG=C.UTF-8 LC_ALL=C.UTF-8 dbus-run-session -- bash -euo pipefail -s -- "$cli" <<'TEST'
cd "$HOME"
cli=$1
mkdir -m 700 pulse
pulseaudio -n --daemonize=no --exit-idle-time=-1 -L module-native-protocol-unix \
  -L 'module-null-sink sink_name=ol_qa' >pulse.log 2>&1 &
daemon=$!
cleanup() {
  result=$?
  if (( result )); then cat pulse.log app.log devices.json events.log 2>/dev/null || true; fi
  for child in $(jobs -pr); do kill "$child" 2>/dev/null || true; done
}
trap cleanup EXIT
for i in {1..50}; do
  kill -0 "$daemon"
  if pactl info >/dev/null 2>&1; then break; fi
  sleep .1
done
pactl list short sources | grep 'ol_qa.monitor'
stdbuf -oL pactl subscribe >events.log &
"$cli" --headless >app.log 2>&1 &
app=$!
for i in {1..60}; do
  kill -0 "$app"
  if timeout 3 "$cli" ctl status --json >status.json 2>/dev/null; then break; fi
  sleep .2
done
python3 -c 'import json; s=json.load(open("status.json")); assert s["ok"] and s["headless"]'
query() { echo '{}' | timeout 4 "$cli" ctl config call "$1"; }
wait_inventory() {
  for i in {1..45}; do
    query list_microphone_devices >devices.json
    if python3 - "$1" <<'PY'
import json, sys
expected = [{"id": "pulseaudio:ol_fixture", "isDefault": True, "name": "OpenLessFixture"}]
sys.exit(json.load(open("devices.json")) != (expected if sys.argv[1] == "attached" else []))
PY
    then
      test "$(query check_microphone_permission)" = '"notApplicable"'
      test "$(query check_accessibility_permission)" = '"notApplicable"'
      return
    fi
    sleep .3
  done
  return 1
}
wait_inventory empty
remap=$(pactl load-module module-remap-source master=ol_qa.monitor source_name=ol_fixture \
  source_properties=device.description=OpenLessFixture)
pactl set-default-source ol_fixture
wait_inventory attached
pactl unload-module "$remap"
wait_inventory empty
timeout 5 "$cli" ctl quit
wait "$app"
# Creating the remapped source itself creates exactly one internal connection.
# Even short-lived test recordings would add another source-output event.
test "$(grep -c "Event 'new' on source-output" events.log)" = 1
echo "PASS Linux input hotplug, monitor filtering, passive permission queries and shutdown"
TEST
