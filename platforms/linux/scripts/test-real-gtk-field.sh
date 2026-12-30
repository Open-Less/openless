#!/usr/bin/env bash
# Run the real GTK AT-SPI contract against a private Wayland seat and session bus.
set -euo pipefail
sandbox_parent=$(realpath "${1:?usage: test-real-gtk-field.sh TEMP_DIRECTORY}")
cd "$(dirname "$0")/../../.."
probe="$PWD/platforms/linux/host/tests/fixtures/real_gtk_probe.py"

# Build before clearing the environment so Cargo can reuse the job's toolchain and cache.
contract=$(cargo test --locked -p openless-desktop-host -p openless-linux-host -p openless-linux-runtime \
  --test native_adapters_contract --no-run --message-format=json | python3 -c '
import json
import sys

artifacts = (
    event["executable"]
    for event in map(json.loads, sys.stdin)
    if event["reason"] == "compiler-artifact"
    and event["target"]["name"] == "native_adapters_contract"
    and event["target"]["kind"] == ["test"]
    and event.get("executable")
)
paths = list(artifacts)
if len(paths) != 1:
    sys.exit("expected one native_adapters_contract executable")
print(paths[0])
')
test -x "$contract"

sandbox=$(mktemp -d "$sandbox_parent/openless-gtk.XXXXXXXX")
trap 'rm -rf -- "$sandbox"' EXIT
mkdir -m 700 "$sandbox/home" "$sandbox/runtime" "$sandbox/tmp"
env -i PATH="$PATH" HOME="$sandbox/home" XDG_RUNTIME_DIR="$sandbox/runtime" \
  TMPDIR="$sandbox/tmp" LANG=C.UTF-8 XDG_SESSION_TYPE=wayland GDK_BACKEND=wayland \
  DBUS_SYSTEM_BUS_ADDRESS="unix:path=$sandbox/runtime/no-system-bus" \
  timeout --kill-after=5s 60s dbus-run-session -- \
  bash -euo pipefail -s -- "$probe" "$contract" <<'SESSION'
cd "$HOME"
cleanup() {
  result=$?
  for child in $(jobs -pr); do kill "$child" 2>/dev/null || true; done
  wait || true
  if (( result != 0 )); then
    tail -n 25 sway.log keyboard.log probe.log 2>/dev/null || true
  fi
}
trap cleanup EXIT
trap 'exit 143' TERM

export WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1
printf 'output HEADLESS-1 resolution 800x600\nxwayland disable\n' >sway.conf
sway -c "$HOME/sway.conf" >sway.log 2>&1 &
compositor=$!
for _ in {1..100}; do
  kill -0 "$compositor"
  for socket in wayland-0 wayland-1; do
    if [[ -S "$XDG_RUNTIME_DIR/$socket" ]]; then
      export WAYLAND_DISPLAY="$socket"
      break 2
    fi
  done
  sleep .1
done
: "${WAYLAND_DISPLAY:?private Sway socket did not appear}"

gdbus call --session --timeout 5 --dest org.a11y.Bus --object-path /org/a11y/bus \
  --method org.freedesktop.DBus.Properties.Set org.a11y.Status IsEnabled '<true>' >/dev/null
# Prewarm the registry before the adapter's short native D-Bus deadline.
accessibility_bus=$(gdbus call --session --timeout 5 --dest org.a11y.Bus --object-path /org/a11y/bus \
  --method org.a11y.Bus.GetAddress | python3 -c 'import ast, sys; print(ast.literal_eval(sys.stdin.read())[0])')
gdbus call --address "$accessibility_bus" --timeout 5 --dest org.a11y.atspi.Registry \
  --object-path /org/a11y/atspi/registry --method org.a11y.atspi.Registry.GetRegisteredEvents >/dev/null

# Supply a keyboard capability to the headless seat without sending any keys.
wtype -s 60000 >keyboard.log 2>&1 &
keyboard=$!
python3 "$1" >probe.log 2>&1 &
probe=$!
ready=false
for _ in {1..100}; do
  for child in "$compositor" "$keyboard" "$probe"; do kill -0 "$child"; done
  if [[ "$(gdbus call --session --timeout 1 --dest org.openless.RealTextProbe \
    --object-path /org/openless/Probe --method org.openless.RealTextProbe.Ready 2>/dev/null)" == '(true,)' ]]; then
    ready=true
    break
  fi
  sleep .1
done
if [[ "$ready" != true ]]; then
  echo 'GTK fixture did not gain focus' >&2
  exit 1
fi

OPENLESS_REAL_TEXT_PROBE=1 timeout --kill-after=3s 20s "$2" --ignored --exact real_gtk_field \
  --test-threads=1 --format=pretty --show-output | tee contract.log
if ! grep -Fxq 'test real_gtk_field ... ok' contract.log; then
  echo 'real_gtk_field did not report success' >&2
  exit 1
fi
SESSION
