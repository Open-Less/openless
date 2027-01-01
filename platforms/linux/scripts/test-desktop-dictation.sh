#!/usr/bin/env bash
# Exercise the shipped Linux desktop's microphone -> HTTP ASR -> editor path.
# Private X11 display, D-Bus, Secret Service, PulseAudio, and temporary HOME.
set -euo pipefail
if (( $# != 1 )); then
  echo "Usage: $0 <openless-desktop-bin>" >&2
  exit 2
fi
app=$(realpath "$1")
window_helpers=$(realpath "$(dirname "$0")/x11-fixture-windows.sh")
history_surface=$(realpath "$(dirname "$0")/check-desktop-surface.py")
test -x "$app"
for tool in fc-list dbus-daemon dbus-run-session xvfb-run openbox xdotool xprop xwininfo xclip xmessage gnome-keyring-daemon \
    pulseaudio pactl pacat gdbus python3; do
  command -v "$tool" >/dev/null || { echo "Missing $tool" >&2; exit 2; }
done
sandbox=$(mktemp -d)
trap 'rm -rf -- "$sandbox"' EXIT
env -i HOME="$sandbox" XDG_RUNTIME_DIR="$sandbox" PATH="$PATH" LANG=C.UTF-8 \
  OPENLESS_DATA_DIR="$sandbox/data" PULSE_SERVER="unix:$sandbox/pulse/native" OPENLESS_TRACE_DICTATION=1 \
  OPENLESS_LOG='info,openless_linux_host::text_access=debug,openless_linux_host::native_insertion=debug,openless_linux_host::active_window=debug' \
  ALSA_CONFIG_PATH=/dev/null NO_PROXY=127.0.0.1 HTTPS_PROXY=http://127.0.0.1:1 \
  HTTP_PROXY=http://127.0.0.1:1 \
  timeout 100 dbus-run-session -- xvfb-run -a -s '-screen 0 1440x990x24' \
  bash -euo pipefail -s -- "$app" "$history_surface" "${OPENLESS_HISTORY_EVIDENCE:-}" "$window_helpers" <<'SESSION'
cd "$HOME"
if [[ -z "$(fc-list :lang=zh)" ]]; then
  echo "The long transcript needs Chinese glyphs. Install fonts-noto-cjk." >&2
  exit 2
fi
app=$1
history_surface=$2
evidence=$3
source "$4"
trap 'printf "Dictation fixture failed at session line %d (exit %d)\n" "$LINENO" "$?" >&2' ERR
cleanup() {
  if (( $? )); then
    if [[ -n "$evidence" && -n "${main:-}" ]]; then
      import -window "$main" "$evidence/native-history-failure.png" || true
    fi
    grep -E '\[text-target\]|\[insert-diagnostics\]' app.log 2>/dev/null | tail -80 || true
    if [[ -f activation.log ]]; then tail -30 activation.log; fi
    if [[ -f focus.log ]]; then tail -10 focus.log; fi
    grep -E "WARN|invalid|\[hotkey\]" app.log 2>/dev/null | tail -18 || true
    for f in editor app.log editor.log status.json history.json access.json keyring.log sysbus.log login1.log; do
      if [[ -f $f ]]; then echo "=== $f ==="; tail -c 1400 "$f"; echo; fi
    done
  fi
  if [[ -n "$evidence" ]]; then
    for f in activation.log focus.log access.json; do
      if [[ -f "$f" ]]; then cp "$f" "$evidence/native-history-$f" || true; fi
    done
    grep -E '\[text-target\]|\[insert-diagnostics\]' app.log >"$evidence/native-history-target.log" || true
  fi
  for child in "${wallet:-}" $(jobs -pr); do kill "$child" 2>/dev/null || true; done
  wait || true
}
trap cleanup EXIT
mkdir -m 700 pulse
export DBUS_SYSTEM_BUS_ADDRESS="unix:path=$HOME/system-bus.sock"
# Isolate the system bus with a minimal active, unlocked login1 session so
# desktop session fencing does not depend on the host runner's logind state.
dbus-daemon --session --nofork --nopidfile --address="$DBUS_SYSTEM_BUS_ADDRESS" >sysbus.log 2>&1 &
python3 -u - >login1.log 2>&1 <<'LOGIN1' &
import dbus, dbus.service, os, time
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib

DBusGMainLoop(set_as_default=True)
LOGIN1 = "org.freedesktop.login1"
MANAGER = "org.freedesktop.login1.Manager"
SESSION_IFACE = "org.freedesktop.login1.Session"
PROPS = "org.freedesktop.DBus.Properties"
SESSION_PATH = "/org/freedesktop/login1/session/fixture"
USER_PATH = "/org/freedesktop/login1/user/fixture"

class Manager(dbus.service.Object):
    @dbus.service.method(MANAGER, in_signature="u", out_signature="o")
    def GetSessionByPID(self, _pid):
        return dbus.ObjectPath(SESSION_PATH)

    @dbus.service.method(MANAGER, in_signature="s", out_signature="o")
    def GetSession(self, _session_id):
        return dbus.ObjectPath(SESSION_PATH)

    @dbus.service.method(MANAGER, in_signature="ssss", out_signature="h")
    def Inhibit(self, _what, _who, _why, _mode):
        raise dbus.DBusException("sleep inhibitor unavailable in fixture", name="org.freedesktop.DBus.Error.Failed")

    @dbus.service.method(PROPS, in_signature="ss", out_signature="v")
    def Get(self, interface, key):
        if (interface, key) == (MANAGER, "PreparingForSleep"):
            return dbus.Boolean(False)
        if (interface, key) == (MANAGER, "InhibitDelayMaxUSec"):
            return dbus.UInt64(500_000)
        raise dbus.DBusException(f"unknown property {interface}.{key}", name="org.freedesktop.DBus.Error.InvalidArgs")

class Session(dbus.service.Object):
    @dbus.service.method(PROPS, in_signature="ss", out_signature="v")
    def Get(self, interface, key):
        if (interface, key) == (SESSION_IFACE, "User"):
            return dbus.Struct((dbus.UInt32(os.geteuid()), dbus.ObjectPath(USER_PATH)), signature="uo")
        if (interface, key) == (SESSION_IFACE, "Active"):
            return dbus.Boolean(True)
        if (interface, key) == (SESSION_IFACE, "LockedHint"):
            return dbus.Boolean(False)
        raise dbus.DBusException(f"unknown property {interface}.{key}", name="org.freedesktop.DBus.Error.InvalidArgs")

bus = None
for _ in range(50):
    try:
        bus = dbus.bus.BusConnection(os.environ["DBUS_SYSTEM_BUS_ADDRESS"])
        break
    except dbus.DBusException:
        time.sleep(0.05)
if bus is None:
    raise RuntimeError("private system bus did not start")
bus.set_exit_on_disconnect(False)
_manager = Manager(bus, "/org/freedesktop/login1")
_session = Session(bus, SESSION_PATH)
reply = bus.request_name(LOGIN1, dbus.bus.NAME_FLAG_DO_NOT_QUEUE)
assert reply == dbus.bus.REQUEST_NAME_REPLY_PRIMARY_OWNER, reply
GLib.MainLoop().run()
LOGIN1
printf fixture | gnome-keyring-daemon --unlock --components=secrets --foreground >keyring.log 2>&1 &
wallet=$!
start_fixture_desktop
wait_for_owner() {
  local i
  for i in {1..60}; do
    if gdbus call "$1" --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus \
        --method org.freedesktop.DBus.NameHasOwner "$2" 2>/dev/null | grep -q true; then
      return 0
    fi
    sleep .1
  done
  echo "Timed out waiting for $2" >&2
  return 1
}
wait_for_owner --system org.freedesktop.login1
wait_for_owner --session org.freedesktop.secrets
pactl load-module module-remap-source master=ol_qa.monitor source_name=ol_fixture \
  source_properties=device.description=OpenLessFixture >/dev/null
pactl set-default-source ol_fixture
python3 - <<'PCM' | pacat --device=ol_qa --raw --format=s16le --rate=16000 --channels=1 --latency-msec=20 2>pacat.log &
import array, math, sys
samples = array.array("h", (int(8500 * math.sin(2 * math.pi * 440 * i / 16000)) for i in range(16000)))
try:
    for _ in range(100):
        sys.stdout.buffer.write(samples)
except BrokenPipeError:
    pass
PCM

"$app" --minimized >app.log 2>&1 &
pid=$!
call() { timeout 6 "$app" ctl config call "$1"; }
wait_phase() {
  for i in {1..60}; do
    kill -0 "$pid"
    if timeout 3 "$app" ctl status --json >status.json 2>/dev/null &&
       python3 -c 'import json,sys;s=json.load(open("status.json"));sys.exit(not(s["ok"] and s["dictationPhase"]==sys.argv[1]))' "$1"; then
      return
    fi
    sleep .1
  done
  echo "Timed out waiting for $1" >&2
  return 1
}
wait_phase Idle
python3 -c 'import json;s=json.load(open("status.json"));assert s["keyring"]=="Ready" and not s["headless"]'
check_text_access() {
  call get_linux_text_access_status <<<'{}' | python3 -c 'import json,sys;assert json.load(sys.stdin)["enabled"] is (sys.argv[1]=="enabled")' "$1"
}
check_no_restore() {
  # The socket becomes available before the asynchronous login probe completes.
  for i in {1..6}; do check_text_access disabled; sleep .1; done
}
check_no_restore
call enable_linux_text_access <<<'{}' >access.json
check_text_access enabled
# Re-open the persisted database, then prove the saved Auto mode by
# exercising both a short latch and a held press on the new instance.
call update_setting_fields <<<'{"edits":{"/hotkey/mode":"auto","/dictationHotkey":{"primary":"F9","modifiers":[]}}}' >/dev/null
timeout 6 "$app" ctl quit
wait "$pid"
gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus \
  --method org.freedesktop.DBus.Properties.Set org.a11y.Status IsEnabled '<true>'
"$app" --minimized >>app.log 2>&1 &
pid=$!
wait_phase Idle
call get_settings <<<'{}' | python3 -c 'import sys,json;s=json.load(sys.stdin);assert s["hotkey"]["mode"]=="auto" and s["dictationHotkey"]["primary"]=="F9"'
for i in {1..50}; do
  if check_text_access enabled 2>/dev/null; then break; fi
  sleep .1
done
check_text_access enabled

# Keep the initial map and History handoff, including failed activations.
# The separate focus.log below covers only the five uninterrupted edits.
stdbuf -oL xprop -spy -root _NET_ACTIVE_WINDOW >activation.log &
monitor=$!
for i in {1..50}; do
  kill -0 "$monitor"
  if test -s activation.log; then break; fi
  sleep .02
done
test -s activation.log

# A real GTK widget receives edits. Only the transcription endpoint is simulated.
python3 -u - >editor.log 2>&1 <<'EDITOR' &
import array, io, json, threading, time, wave
from http.server import BaseHTTPRequestHandler, HTTPServer
from email.parser import BytesParser
from email.policy import default
from pathlib import Path
import gi
gi.require_version("Gtk", "3.0")
from gi.repository import Gtk

answers = [
    "请检查 src/main.rs 的 foo_bar。\n    let ok = true;\n保留 UTF-8 🚀。",
    "接着运行 cargo test --locked。",
    "按住期间保留 snake_case。",
    "Ctrl+K 用于测试长按。",
    "仅用回车结束录音，不能把换行送进编辑器。\n"
    + "\n".join(
        f"核对 crates/core/src/task_{i:03}.rs 的 retry_{i:03}：\n    let value_{i:03} = input_{i:03}.trim();"
        for i in range(128)
    )
    + "\n保留上面的缩进和标识符，最后一行到此结束 🚀。",
    "切回原窗口也不能沿用旧目标。",
    "不得送到刚切换的窗口。",
    "输入 foo_bar/src.ts",
]
for i, answer in enumerate(answers, 1):
    Path(f"answer{i}").write_text(answer)
    if i <= 5:
        Path(f"expected{i}").write_text("".join(answers[:i]))

class Asr(BaseHTTPRequestHandler):
    def do_POST(self):
        assert self.path == "/v1/audio/transcriptions", self.path
        assert self.headers.get("Authorization") == "Bearer fixture"
        header = "Content-Type: " + self.headers["Content-Type"] + "\r\n\r\n"
        message = BytesParser(policy=default).parsebytes(
            header.encode() + self.rfile.read(int(self.headers["Content-Length"])))
        payload = next(item.get_payload(decode=True) for item in message.iter_parts()
                       if item.get_param("name", header="content-disposition") == "file")
        with wave.open(io.BytesIO(payload), "rb") as audio:
            assert audio.getsampwidth() == 2 and audio.getnchannels() == 1
            samples = array.array("h", audio.readframes(audio.getnframes()))
            assert len(samples) > audio.getframerate() // 4 and max(samples) > 1000
        index = self.server.calls
        self.server.calls += 1
        Path("requests").write_text(str(self.server.calls))
        if self.server.calls in (7, 8):
            Path(f"transcribing-{self.server.calls}").touch()
            for _ in range(250):
                if Path(f"deliver-{self.server.calls}").exists():
                    break
                time.sleep(0.04)
            else:
                raise AssertionError("release the delayed transcription after switching windows")
        reply = json.dumps({"text": answers[index]}, ensure_ascii=False).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(reply)))
        self.end_headers()
        self.wfile.write(reply)

server = HTTPServer(("127.0.0.1", 0), Asr)
server.calls = 0
threading.Thread(target=server.serve_forever, daemon=True).start()
other = Gtk.Window(title="OpenLess secondary fixture")
secondary = Gtk.TextView()
secondary.get_buffer().connect("changed", lambda *_: Path("misdirected").touch())
other.add(secondary)
other.show_all()
window = Gtk.Window(title="OpenLess input fixture")
view = Gtk.TextView()
buffer = view.get_buffer()
buffer.connect("changed", lambda buf: Path("editor").write_text(buf.get_text(*buf.get_bounds(), True)))
window.add(view)
window.set_default_size(800, 480)
window.show_all()
view.grab_focus()
Path("port").write_text(str(server.server_port))
Gtk.main()
EDITOR
editor_pid=$!
for i in {1..50}; do kill -0 "$editor_pid"; if test -s port; then break; fi; sleep .1; done
endpoint="http://127.0.0.1:$(cat port)/v1"
credential() {
  printf '{"account":"asr.%s","provider":"openai-compatible","value":"%s"}' "$1" "$2" | call set_credential >/dev/null
}
credential endpoint "$endpoint"
credential api_key fixture
credential model whisper-1
call set_active_asr_provider <<<'{"provider":"openai-compatible"}' >/dev/null
call update_setting_fields <<'SETTINGS' >/dev/null
{"edits":{"/audioCueOnRecord":false,"/polishSkipMaxChars":256,"/multimodalPipelineEnabled":false,"/streamingInsert":false,"/cursorContextEnabled":true,"/translationHotkey":{"primary":"F10","modifiers":[]},"/skipAutoStyleHotkey":{"primary":"","modifiers":[]}}}
SETTINGS

check_history() {
  python3 - "$1" "$app" <<'CHECK'
import json, subprocess, sys, time
from pathlib import Path

n = int(sys.argv[1])
# Idle releases capture before the terminal history write has committed.
deadline = time.monotonic() + 10
while True:
    raw = subprocess.check_output(
        [sys.argv[2], "ctl", "config", "call", "list_history"], input=b"{}", timeout=6
    )
    Path("history.json").write_bytes(raw)
    entries = json.loads(raw)
    recording = any(entry.get("errorCode") == "recording" for entry in entries)
    if len(entries) >= n and not recording:
        break
    if time.monotonic() >= deadline:
        raise AssertionError(f"history did not settle: expected {n}, got {len(entries)}, recording={recording}")
    time.sleep(0.1)
assert len(entries) == n, (n, len(entries))
assert len({entry["id"] for entry in entries}) == n, "duplicate history session"
for i, entry in enumerate(reversed(entries), 1):
    answer = Path(f"answer{i}").read_text()
    assert entry["finalText"] == answer, f"history changed transcript {i}"
    expected = {6: "copiedFallback", 7: "failed"}.get(i, "inserted")
    assert entry["insertStatus"] == expected, (i, entry["insertStatus"])
    if i == 7:
        assert entry["errorCode"] == "insertClipboardProtected", entry["errorCode"]
    if i == n == 5:
        assert len(answer) > 8192
        print(f"PASS long prompt: {len(answer)} characters, {len(answer.splitlines())} lines in history")
CHECK
}

editor=$(mapped_client 'OpenLess input fixture' 5)
second=$(mapped_client 'OpenLess secondary fixture' 5)
test "$second" != "$editor"
focus_editor() {
  timeout 5 xdotool windowactivate --sync "$editor"
  for i in {1..50}; do
    if test "$(xdotool getactivewindow)" = "$editor" &&
       test "$(xdotool getwindowfocus)" = "$editor" &&
       call get_linux_text_access_status <<<'{}' >access.json &&
       grep -Eq '"targetAvailable": *true' access.json; then
      echo "PASS GTK editor acquired focus and text access ($1)"
      return
    fi
    sleep .1
  done
  echo "No editable GTK focus after $1: editor=$editor active=$(xdotool getactivewindow) keyboard=$(xdotool getwindowfocus)" >&2
  return 1
}

assert_target_cleared() {
  local outside=$1 i
  test "$(xdotool getactivewindow)" = "$outside"
  for i in {1..30}; do
    call get_linux_text_access_status <<<'{}' >access.json
    if grep -Eq '"targetAvailable": *false' access.json; then break; fi
    sleep .05
  done
  grep -Eq '"targetAvailable": *false' access.json
  test "$(xdotool getactivewindow)" = "$outside"
}

# Wait for the GTK bridge to expose a separately verified field before
# showing the main window. A just-mapped widget can predate its AT-SPI tree.
focus_editor "initial map"
# Leave History open behind the editor for the entire run. Neither a new
# navigation nor a foreground transition should be needed to see a commit.
timeout 6 "$app" --frontend=auto
main=$(mapped_client 'OpenLess' 15)
timeout 5 xdotool windowactivate --sync "$main"
xdotool windowmove "$main" 16 40 windowsize "$main" 1240 850
xdotool windowmove "$editor" 802 270 windowsize "$editor" 610 480
python3 "$history_surface" "$pid" ready
xdotool key --clearmodifiers --delay 85 ctrl+2
python3 "$history_surface" "$pid" empty

check_visible_history() {
  local rc=0
  python3 "$history_surface" "$pid" "$1" || rc=$?
  if [[ -n "$evidence" && ( "$1" == 1 || "$1" == 5 || "$1" == 7 || "$rc" != 0 ) ]]; then
    import -window "$main" "$evidence/native-history-live-$1.png"
  fi
  return "$rc"
}

assert_target_cleared "$main"
focus_editor "opening History"
kill -0 "$monitor"
grep -F "$(printf '0x%x' "$main")" activation.log >/dev/null
echo "PASS History cleared the target before the first GTK dictation"
publish_text() {
  local i
  printf '%s' "$1" | xclip -i -selection clipboard 2>>clipboard.log
  for i in {1..50}; do
    if [[ "$(xclip -o -selection clipboard)" == "$1" ]]; then return; fi
    sleep .02
  done
  echo "X11 did not expose the test copy" >&2
  return 1
}
copy_during_asr() {
  local request=$1 i
  for i in {1..100}; do
    if [[ -f transcribing-$request ]]; then break; fi
    sleep .05
  done
  test -f "transcribing-$request"
  publish_text 'clipboard sentinel'
}
publish_text 'clipboard sentinel'
stdbuf -oL xprop -spy -root _NET_ACTIVE_WINDOW >focus.log &
edit_monitor=$!
for i in {1..50}; do
  kill -0 "$edit_monitor"
  if test -s focus.log; then break; fi
  sleep .02
done
grep -F "$(printf '0x%x' "$editor")" focus.log >/dev/null
for round in 1 2 3 4 5; do
  test "$(xdotool getactivewindow)" = "$editor"
  case $round in
    1) xdotool key F9 ;;
    2) timeout 5 "$app" --toggle-dictation ;;
    3) xdotool keydown F9 ;;
    4)
      call update_setting_fields <<<'{"edits":{"/hotkey/mode":"hold","/dictationHotkey":{"primary":"K","modifiers":["ctrl"]}}}' >/dev/null
      sleep .15
      xdotool keydown Control_L keydown k
      ;;
    5)
      call set_active_style_pack <<<'{"id":"builtin.raw"}' >/dev/null
      call update_setting_fields <<<'{"edits":{"/hotkey/mode":"toggle","/enterToFinishRecording":true,"/dictationHotkey":{"primary":"F9","modifiers":[]}}}' >/dev/null
      sleep .15
      xdotool key F9
      ;;
  esac
  wait_phase Recording
  if (( round == 4 )); then
    xdotool keyup Control_L
    sleep .6
  fi
  sleep .72
  case $round in
    1) xdotool key F9 ;;
    2) timeout 5 "$app" --toggle-dictation ;;
    3) xdotool keyup F9 ;;
    4) xdotool keyup k ;;
    5) xdotool key Return ;;
  esac
  wait_phase Idle
  for i in {1..100}; do
    if cmp -s "expected$round" editor; then break; fi
    sleep .1
  done
  check_history "$round"
  check_visible_history "$round"
  cmp "expected$round" editor
  test "$(cat requests)" = "$round"
  test "$(xdotool getactivewindow)" = "$editor"
  test "$(xclip -o -selection clipboard)" = "clipboard sentinel"
  kill -0 "$edit_monitor"
  if grep -vF "$(printf '0x%x' "$editor")" focus.log | grep -q 'window id'; then
    cat focus.log
    exit 1
  fi
  if (( round == 1 )); then
    awk '
      /\[text-target\] verified active client across initial notification/ { crossing = 1 }
      /\[text-target\] focus candidate editable=true/ {
        reconciled = crossing
        crossing = 0
        bound = /window_bound=true/
        anchored = /anchored=true/
        pending = /probe=true/
        late = 0
      }
      /\[text-target\] verified late X11 metadata/ { late = 1 }
      END { printf "First F9 focus metadata: bound=%d pending=%d late=%d anchored=%d reconciled=%d\n", bound, pending, late, anchored, reconciled }
    ' app.log
  fi
done
# Seal the uninterrupted edits before the deliberate activation tests.
kill "$edit_monitor"
wait "$edit_monitor" || test "$?" -eq 143
if grep -vF "$(printf '0x%x' "$editor")" focus.log | grep -q 'window id'; then
  cat focus.log
  exit 1
fi
# Timings use the real desktop, a private virtual microphone and a synthetic
# editor. Report only durations, never document text or process details.
python3 - <<'TIMINGS'
from pathlib import Path
import re
rows = {}
for line in Path("app.log").read_text(errors="replace").splitlines():
    match = re.search(r"\[main-dictation-trace\] run=\w+ recording=(\d+) elapsed_ms=(\d+) stage=(\w+)", line)
    if not match:
        continue
    number, elapsed, stage = match.groups()
    row = rows.setdefault(int(number), {})
    row.setdefault(stage, int(elapsed))
    press = re.search(r"press_to_reservation_us=(\d+)", line)
    if press:
        row["press_us"] = int(press[1])
assert len(rows) == 5, rows
for number, row in sorted(rows.items()):
    start = row["begin"]
    controls = row["controls_layout"] - start
    audio = row["audio_frame"] - start
    context = row["context_ready"] - start
    assert min(controls, context, audio) >= 0 and context <= audio, row
    print(f"PASS desktop start #{number}: controls_ms={controls} context_ms={context} "
          f"first_audio_ms={audio} press_to_reservation_us={row.get('press_us', 'n/a')}")
TIMINGS
awk '/\[text-target\] awaiting classification on the original field/ { n++ }
     END { printf "Focus notifications settled before capture: %d\n", n }' app.log
# Exercise the actual History surface before opening the recovery inbox.
# The five edits above must still have completed without any window switch.
for cycle in {1..12}; do
  timeout 5 xdotool windowactivate --sync "$main"
  assert_target_cleared "$main"
  focus_editor "History return $cycle"
  test "$(xdotool getactivewindow)" = "$editor"
done
kill -0 "$monitor"
test "$(cat requests)" = 5
cmp expected5 editor
test ! -e misdirected
test "$(xclip -o -selection clipboard)" = "clipboard sentinel"
echo "PASS 12 History to GTK returns with fresh text access"
# When a passive grab masks focus events, even an X client without
# accessibility support must invalidate the original field.
xmessage -title "OpenLess X11 fixture" "Window without AT-SPI" >/dev/null 2>&1 &
other=$(mapped_client 'OpenLess X11 fixture' 5)
call update_setting_fields <<<'{"edits":{"/hotkey/mode":"hold","/dictationHotkey":{"primary":"F9","modifiers":[]}}}' >/dev/null
timeout 5 xdotool windowactivate --sync "$editor"
for round in 6 7; do
  for i in {1..50}; do
    if call get_linux_text_access_status <<<'{}' >access.json && grep -Eq '"targetAvailable": *true' access.json; then break; fi
    sleep .1
  done
  grep -Eq '"targetAvailable": *true' access.json
  sleep .15
  xdotool keydown F9
  wait_phase Recording
  if (( round == 6 )); then
    timeout 5 xdotool windowactivate --sync "$other"
    sleep .2
    timeout 5 xdotool windowactivate --sync "$editor"
    expected_window=$editor
  else
    timeout 5 xdotool windowactivate --sync "$second"
    expected_window=$second
  fi
  sleep .55
  xdotool keyup F9
  if (( round == 7 )); then
    copy_during_asr 7
    touch deliver-7
  fi
  wait_phase Idle
  check_history "$round"
  check_visible_history "$round"
  test "$(xdotool getactivewindow)" = "$expected_window"
  if (( round == 6 )); then
    xclip -o -selection clipboard | cmp answer6 -
    echo "PASS rejected target preserved one exact manual copy"
  else
    test "$(xclip -o -selection clipboard)" = "clipboard sentinel"
    echo "PASS new X11 copy during transcription survived the rejected target"
  fi
  cmp expected5 editor
  test ! -e misdirected
  test "$(cat requests)" = "$round"
done
# Refuse only history writes in this private fixture. The eighth recording loses
# its destination as well. Its two copies must still reach the real clipboard.
archive_fixture() {
  python3 - "$1" <<'ARCHIVE'
from contextlib import closing
from pathlib import Path
import sqlite3, sys

database = Path.home() / "data" / "openless.sqlite3"
assert database.is_file() and database.resolve() == database
with closing(sqlite3.connect(database.as_uri() + "?mode=rw", uri=True)) as db, db:
    assert db.execute("SELECT count(*) FROM history_session").fetchone() == (7,)
    for operation in ("INSERT", "UPDATE"):
        name = f"fixture_reject_{operation}"
        if sys.argv[1] == "refuse":
            db.execute(f"""CREATE TRIGGER {name} BEFORE {operation} ON history_session
                           BEGIN SELECT RAISE(ABORT, 'fixture archive unavailable'); END""")
        else:
            assert sys.argv[1] == "restore"
            db.execute(f"DROP TRIGGER {name}")
ARCHIVE
}
call update_setting_fields <<<'{"edits":{"/chineseScriptPreference":"traditional"}}' >/dev/null
archive_fixture refuse
publish_text 'before delayed recognition'
focus_editor "archive fault"
xdotool keydown F9
wait_phase Recording
sleep .55
xdotool keyup F9
# Switch between two windows of one GTK process after the passive grab
# has expired, then return before the ASR server releases its response.
copy_during_asr 8
sleep .2
timeout 5 xdotool windowactivate --sync "$second"
test "$(xdotool getactivewindow)" = "$second"
sleep .2
focus_editor "return during transcription"
touch deliver-8
wait_phase Idle
test "$(cat requests)" = 8
test "$(xclip -o -selection clipboard)" = "clipboard sentinel"
cmp expected5 editor
test ! -e misdirected
timeout 5 xdotool windowactivate --sync "$main"
python3 "$history_surface" "$pid" recovery
echo "PASS delayed transcription rejected after a same-process window switch, unarchived text recovered"
if [[ -n "$evidence" ]]; then
  import -window "$main" "$evidence/native-history-recovery.png"
fi
archive_fixture restore
check_history 7
# Each activation must independently lose the old destination and acquire
# the actual GTK receiver. Status probes must never grant a stale target.
for cycle in {1..12}; do
  timeout 5 xdotool windowactivate --sync "$other"
  assert_target_cleared "$other"
  focus_editor "activation $cycle"
  test "$(xdotool getactivewindow)" = "$editor"
done
test "$(cat requests)" = 8
cmp expected5 editor
test ! -e misdirected
echo "PASS 12 GTK reactivations with a cleared target outside the editor"
call disable_linux_text_access <<<'{}' >access.json
check_text_access disabled
timeout 6 "$app" ctl quit
wait "$pid"
"$app" --minimized >>app.log 2>&1 &
pid=$!
wait_phase Idle
check_no_restore
check_history 7
echo "PASS seven distinct, settled dictation records survived restart"
timeout 6 "$app" ctl quit
wait "$pid"
echo "PASS text access requires a grant and preserves both enable and disable across restart"
cmp expected5 editor
test ! -e misdirected
echo "PASS Linux desktop persisted Auto (tap and hold), CLI and chord Hold: isolated microphone, wallet and local ASR, five exact GTK edits including Toggle + Enter, both focus switches rejected"
SESSION
