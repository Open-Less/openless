#!/usr/bin/env bash
# Exercise the installed CLI or a locally built binary. Use a private PulseAudio
# daemon with no hardware discovery, an empty HOME and an isolated D-Bus.
set -euo pipefail
cli=$(realpath "$1")
test -x "$cli"
contract=""
if [[ ${2:-} == --audio ]]; then
  contract=$(cargo test --locked -p openless-desktop-host -p openless-linux-host -p openless-linux-runtime --test cpal_contract --no-run --message-format=json |
    python3 -c 'import json,sys; print(*[e["executable"] for e in map(json.loads,sys.stdin) if e.get("executable") and e["target"]["name"]=="cpal_contract"])')
  test -x "$contract"
fi
sandbox=$(mktemp -d)
trap 'rm -rf -- "$sandbox"' EXIT
env -i PATH="$PATH" HOME="$sandbox" XDG_RUNTIME_DIR="$sandbox" \
  OPENLESS_DATA_DIR="$sandbox/data" PULSE_SERVER="unix:$sandbox/pulse/native" \
  LANG=C.UTF-8 LC_ALL=C.UTF-8 ALSA_CONFIG_PATH=/dev/null \
  dbus-run-session -- bash -euo pipefail -s -- "$cli" "$contract" <<'TEST'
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
if [[ -n "$2" ]]; then
  export OPENLESS_AUDIO_FIXTURE="$HOME"
  pactl load-module module-remap-source master=ol_qa.monitor source_name=ol_fixture \
    source_properties=device.description=OpenLessFixture >/dev/null
  pactl set-default-source ol_fixture
  timeout 25 "$2" --ignored --exact cpal_device_discovery_and_lifecycle_are_classified --format pretty | tee discovery.log
  grep -Fq 'test cpal_device_discovery_and_lifecycle_are_classified ... ok' discovery.log
  parec --device=ol_qa.monitor --raw --format=s16le --rate=16000 --channels=1 --latency-msec=15 >speaker.pcm &
  monitor=$!
  for i in {1..80}; do
    if [[ -s speaker.pcm ]]; then break; fi
    sleep .05
  done
  test -s speaker.pcm
  timeout 30 "$2" --ignored --exact isolated_pulse_session_owns_feedback_and_restores_only_the_original_sink --show-output --format pretty | tee feedback.log
  grep -Fq 'test isolated_pulse_session_owns_feedback_and_restores_only_the_original_sink ... ok' feedback.log
  kill -INT "$monitor"
  wait "$monitor" || true
  python3 - <<'WAVE'
import array, math
samples = array.array("h", open("speaker.pcm", "rb").read())
# The envelope decays exponentially into silence. Check the actual notes
# and their spacing instead of thresholding the nominal 265 ms duration.
start = next((i for i, value in enumerate(samples) if abs(value) > 900), None)
assert start is not None, "no audible start cue reached the virtual speaker"
def amplitude(segment, frequency):
    angle = 2 * math.pi * frequency / 16_000
    sine = sum(v * math.sin(angle * i) for i, v in enumerate(segment))
    cosine = sum(v * math.cos(angle * i) for i, v in enumerate(segment))
    return 2 * math.hypot(sine, cosine) / len(segment)
for offset_ms, pitch, other in ((0, 880, 1108.73), (95, 1108.73, 880)):
    pos = start + offset_ms * 16
    segment = samples[pos:pos + 32 * 16]
    assert len(segment) == 512
    tone = amplitude(segment, pitch)
    assert tone > 600 and tone > 4 * amplitude(segment, other), (offset_ms, pitch, tone)
    print(f"verified {pitch} Hz at +{offset_ms} ms, amplitude {tone:.1f}")
assert max(map(abs, samples[start + 270 * 16:]), default=0) < 300, "unexpected late playback"
print("PASS both start notes, clean microphone frames and output restoration")

WAVE
fi
TEST

if [[ -n "$contract" ]]; then
  test -x "$(command -v wireplumber)"
  test -x "$(command -v wpctl)"
  export contract
  dir="$sandbox/wire"
  mkdir -m 700 "$dir"
env -i PATH="$PATH" HOME="$dir" XDG_RUNTIME_DIR="$dir" LC_ALL=C.UTF-8 \
  OPENLESS_AUDIO_FIXTURE="$dir" dbus-run-session -- bash -euo pipefail -s -- "$contract" <<'PWT'
cd "$HOME"
cleanup() {
  for child in $(jobs -pr); do kill -TERM "$child" 2>/dev/null || true; done
  wait || true
}
trap cleanup EXIT
start() {
  pipewire >pw.log 2>&1 &
  server=$!
  for i in {1..60}; do [[ -S "$HOME/pipewire-0" ]] && break; sleep .05; done
  wireplumber >wp.log 2>&1 &
  manager=$!
  # An idle null sink can accept a mute command without applying the change.
  pw-cli create-node adapter '{ factory.name = support.null-audio-sink node.name = ol_sink node.always-process = true node.description = OpenLessOutput media.class = Audio/Sink object.linger = true audio.position = [ FL FR ] }'
  for i in {1..60}; do
    if wpctl inspect @DEFAULT_AUDIO_SINK@ 2>/dev/null | grep -F ol_sink >/dev/null; then return; fi
    sleep .05
  done
  tail -8 wp.log; wpctl status; exit 1
}
start

wpctl set-mute @DEFAULT_AUDIO_SINK@ 0
wpctl status | sed -n '1p'
timeout 25 "$1" --ignored --exact isolated_pipewire_replaced_server_is_not_unmuted --format pretty >restarted.log 2>&1 &
check=$!
for i in {1..150}; do
  kill -0 "$check" || { cat restarted.log; exit 1; }
  [[ -f "$HOME/restart" ]] && break
  sleep .04
done
test -f "$HOME/restart"
kill -TERM "$manager" "$server"
wait "$manager" || true
wait "$server" || true
start
wpctl status | sed -n '1p'
wpctl set-mute @DEFAULT_AUDIO_SINK@ 1
touch "$HOME/replaced"
wait "$check" || { cat restarted.log; exit 1; }
cat restarted.log
grep -Fq 'test isolated_pipewire_replaced_server_is_not_unmuted ... ok' restarted.log
PWT
fi
