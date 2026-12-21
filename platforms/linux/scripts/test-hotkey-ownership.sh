#!/usr/bin/env bash
# Exercise #1685 Linux hotkey ownership handoff on a real desktop binary and a
# locally built fcitx5 plugin directory inside an isolated X11/D-Bus/PulseAudio
# session. Does not touch host settings, session services, or input devices.
#
# Usage: test-hotkey-ownership.sh <openless-desktop-bin> <fcitx5-plugin-dir>
set -euo pipefail

if (( $# != 2 )); then
  echo "Usage: $0 <openless-desktop-bin> <fcitx5-plugin-dir>" >&2
  exit 2
fi

for cmd in dbus-run-session xvfb-run openbox pulseaudio pactl xprop gdbus fcitx5 pkg-config python3; do
  command -v "$cmd" >/dev/null || { echo "Missing required command: $cmd" >&2; exit 2; }
done

app=$(realpath "$1")
addon=$(realpath "$2")
test -x "$app"
test -s "$addon/libopenless.so" && test -s "$addon/openless.conf"
fcitx_libdir=$(pkg-config --variable=libdir Fcitx5Core)
test -d "$fcitx_libdir/fcitx5"

sandbox=$(mktemp -d)
trap 'rm -rf -- "$sandbox"' EXIT

env -i PATH="$PATH" HOME="$sandbox" XDG_RUNTIME_DIR="$sandbox" \
  OPENLESS_DATA_DIR="$sandbox/data" PULSE_SERVER="unix:$sandbox/pulse/native" \
  LANG=C.UTF-8 LC_ALL=C.UTF-8 ALSA_CONFIG_PATH=/dev/null \
  FCITX_ADDON_DIRS="$addon:$fcitx_libdir/fcitx5" \
  timeout 90 dbus-run-session -- xvfb-run -a -s '-screen 0 1440x990x24' \
  bash -euo pipefail -s -- "$app" "$addon" <<'TEST'
cd "$HOME"
app=$1
addon=$2
addon_so="$addon/libopenless.so"
fcitx_conf=".config/fcitx5/conf/openless.conf"
mkdir -m 700 pulse
mkdir -p .config/fcitx5/conf .local/share/fcitx5/addon
cp "$addon/openless.conf" .local/share/fcitx5/addon/

cleanup() {
  local rc=$?
  if (( rc != 0 )); then
    for log in app.log ime-1.log ime-2.log pulse.log wm.log status.json "$fcitx_conf"; do
      if [[ -f "$log" ]]; then
        echo "=== $log ===" >&2
        tail -n 30 "$log" >&2 || true
      fi
    done
  fi
  local pids
  pids=$(jobs -pr || true)
  if [[ -n "$pids" ]]; then
    kill -TERM $pids 2>/dev/null || true
    for _ in {1..30}; do
      pids=$(jobs -pr || true)
      [[ -z "$pids" ]] && break
      sleep .1
    done
    if [[ -n "$pids" ]]; then
      kill -KILL $pids 2>/dev/null || true
    fi
    wait 2>/dev/null || true
  fi
}
trap cleanup EXIT

cat >check.py <<'PY'
import ctypes
import json
import os
import sys

def check_x11_grab(expected):
    lib = ctypes.CDLL("libX11.so.6")
    class XErrorEvent(ctypes.Structure):
        _fields_ = [
            ("type", ctypes.c_int),
            ("display", ctypes.c_void_p),
            ("resourceid", ctypes.c_ulong),
            ("serial", ctypes.c_ulong),
            ("error_code", ctypes.c_ubyte),
            ("request_code", ctypes.c_ubyte),
            ("minor_code", ctypes.c_ubyte),
        ]
    handler_type = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_void_p, ctypes.POINTER(XErrorEvent))
    lib.XOpenDisplay.argtypes = [ctypes.c_char_p]
    lib.XOpenDisplay.restype = ctypes.c_void_p
    lib.XDefaultRootWindow.argtypes = [ctypes.c_void_p]
    lib.XDefaultRootWindow.restype = ctypes.c_ulong
    lib.XKeysymToKeycode.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
    lib.XKeysymToKeycode.restype = ctypes.c_ubyte
    lib.XGrabKey.argtypes = [
        ctypes.c_void_p, ctypes.c_int, ctypes.c_uint,
        ctypes.c_ulong, ctypes.c_int, ctypes.c_int, ctypes.c_int,
    ]
    lib.XGrabKey.restype = ctypes.c_int
    lib.XUngrabKey.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_uint, ctypes.c_ulong]
    lib.XUngrabKey.restype = ctypes.c_int
    lib.XSync.argtypes = [ctypes.c_void_p, ctypes.c_int]
    lib.XSync.restype = ctypes.c_int
    lib.XCloseDisplay.argtypes = [ctypes.c_void_p]
    lib.XCloseDisplay.restype = ctypes.c_int
    lib.XSetErrorHandler.argtypes = [handler_type]
    lib.XSetErrorHandler.restype = handler_type

    errors = []
    @handler_type
    def on_error(_dpy, ev):
        errors.append(ev.contents.error_code)
        return 0

    dpy = lib.XOpenDisplay(None)
    assert dpy, "XOpenDisplay failed"
    try:
        kc = lib.XKeysymToKeycode(dpy, 0xFFC6)  # F9
        assert kc != 0, "F9 (0xffc6) is not mapped in Xvfb keymap"
        root = lib.XDefaultRootWindow(dpy)
        prev = lib.XSetErrorHandler(on_error)
        try:
            lib.XGrabKey(dpy, kc, 0, root, 0, 1, 1)
            lib.XSync(dpy, 0)
            if not errors:
                lib.XUngrabKey(dpy, kc, 0, root)
                lib.XSync(dpy, 0)
        finally:
            lib.XSetErrorHandler(prev)
    finally:
        lib.XCloseDisplay(dpy)

    if expected == "grabbed":
        assert errors == [10], f"expected BadAccess (10) on F9 grab, got {errors}"
    elif expected == "free":
        assert errors == [], f"expected F9 grab to be free, got X11 errors {errors}"
    else:
        raise ValueError(expected)

def check_status(path, mode):
    with open(path, encoding="utf-8") as fh:
        s = json.load(fh)
    assert s["ok"] is True, s
    assert s["headless"] is False, s
    assert s["session"] == "x11", s
    assert s["dictationPhase"] == "Idle", s["dictationPhase"]
    hs = s["hotkeyStatus"]
    hk = s["hotkeys"]
    ad = s["adapters"]
    assert hs == hk["effective"], (hs, hk["effective"])
    assert hk["globalShortcuts"]["active"] is False, hk["globalShortcuts"]
    assert not (hk["fcitx5"]["active"] and hk["x11"]["active"]), ("dual active", hk)
    assert ad["fcitx5Hotkeys"] == hk["fcitx5"]["active"], (ad, hk)
    assert ad["x11Hotkeys"] == hk["x11"]["active"], (ad, hk)
    assert ad["globalShortcutsPortal"] == hk["globalShortcuts"]["active"], (ad, hk)
    if hs["state"] == "installed":
        if hs["adapter"] == "fcitx5":
            assert hk["fcitx5"]["active"] is True, (hs, hk)
        elif hs["adapter"] == "x11":
            assert hk["x11"]["active"] is True, (hs, hk)
    if mode == "any":
        return
    assert s["capabilities"]["supportsDesktopHotkey"] is True, s["capabilities"]
    assert hk["capturing"] is False, hk
    assert hs["adapter"] == mode, (mode, hs)
    assert hs["state"] == "installed", (mode, hs)
    assert hs.get("message") is None and hs.get("lastError") is None, hs
    assert hk["fcitx5"]["partial"] is False and hk["fcitx5"]["skippedConfigured"] == [], hk["fcitx5"]
    assert hk["fcitx5"]["error"] is None, hk["fcitx5"]
    assert hk["x11"]["partial"] is False and hk["x11"]["error"] is None and hk["x11"]["errorCode"] is None, hk["x11"]
    if mode == "x11":
        assert hk["x11"]["active"] is True and hk["fcitx5"]["active"] is False, hk
        assert ad["x11Hotkeys"] is True and ad["fcitx5Hotkeys"] is False and ad["fcitx5"] is False, ad
    elif mode == "fcitx5":
        assert hk["fcitx5"]["active"] is True and hk["x11"]["active"] is False, hk
        assert ad["fcitx5Hotkeys"] is True and ad["fcitx5"] is True and ad["x11Hotkeys"] is False, ad
    else:
        raise ValueError(mode)

def check_maps(pid, expected_so):
    expected_real = os.path.realpath(expected_so)
    paths = set()
    with open(f"/proc/{pid}/maps", encoding="utf-8") as fh:
        for line in fh:
            if "libopenless" in line:
                cols = line.split(None, 5)
                assert len(cols) == 6, line
                raw_path = cols[5].strip()
                assert not raw_path.endswith("(deleted)"), raw_path
                paths.add(os.path.realpath(raw_path))
    assert paths == {expected_real}, (paths, expected_real)

def check_conf(path):
    with open(path, encoding="utf-8") as fh:
        lines = [line.rstrip("\n") for line in fh]
    expected = (
        "TriggerRawSym=65478",
        "TriggerRawStates=0",
        "QaRawSym=0",
        "QaRawStates=0",
        "TranslationRawSym=65505",
        "TranslationRawStates=0",
    )
    for entry in expected:
        assert lines.count(entry) == 1, (entry, lines)
    for line in lines:
        if line.startswith("CustomDictationKey="):
            assert line == "CustomDictationKey=", line

def check_setting(path):
    with open(path, encoding="utf-8") as fh:
        res = json.load(fh)
    dh = res["preferences"]["dictationHotkey"]
    assert dh["primary"] == "F9" and dh["modifiers"] == [], dh

cmd = sys.argv[1]
if cmd == "grab":
    check_x11_grab(sys.argv[2])
elif cmd == "status":
    check_status(sys.argv[2], sys.argv[3])
elif cmd == "maps":
    check_maps(sys.argv[2], sys.argv[3])
elif cmd == "conf":
    check_conf(sys.argv[2])
elif cmd == "setting":
    check_setting(sys.argv[2])
else:
    raise SystemExit(f"unknown check command: {cmd}")
PY

dbus_has_no_owner() {
  timeout 5 gdbus call --session --dest org.freedesktop.DBus \
    --object-path /org/freedesktop/DBus \
    --method org.freedesktop.DBus.NameHasOwner org.fcitx.Fcitx5 | grep -qx '(false,)'
}

dbus_owner_and_pid() {
  local owner pid_out
  owner=$(timeout 5 gdbus call --session --dest org.freedesktop.DBus \
    --object-path /org/freedesktop/DBus \
    --method org.freedesktop.DBus.GetNameOwner org.fcitx.Fcitx5 2>/dev/null \
    | sed -n "s/^('\([^']*\)',)$/\1/p")
  [[ -n "$owner" ]] || return 1
  pid_out=$(timeout 5 gdbus call --session --dest org.freedesktop.DBus \
    --object-path /org/freedesktop/DBus \
    --method org.freedesktop.DBus.GetConnectionUnixProcessID "$owner" 2>/dev/null \
    | sed -n 's/^(uint32 \([0-9][0-9]*\),)$/\1/p')
  [[ -n "$pid_out" ]] || return 1
  echo "$owner $pid_out"
}

wait_no_fcitx() {
  for _ in {1..100}; do
    if dbus_has_no_owner; then return 0; fi
    sleep .1
  done
  echo "org.fcitx.Fcitx5 still has a D-Bus owner" >&2
  return 1
}

wait_status() {
  local mode=$1
  local last_err=""
  for _ in {1..120}; do
    kill -0 "$app_pid"
    if timeout 3 "$app" ctl status --json >status.json 2>/dev/null; then
      # Invariants must hold at every polled instant, including transitions.
      python3 check.py status status.json any
      if last_err=$(python3 check.py status status.json "$mode" 2>&1); then
        return 0
      fi
    fi
    sleep .1
  done
  echo "Timed out waiting for hotkey ownership state '$mode': $last_err" >&2
  return 1
}

start_fcitx() {
  local log=$1
  local out_owner_var=$2
  local out_pid_var=$3
  fcitx5 -D --disable classicui,notifications >"$log" 2>&1 &
  local ime=$!
  local pair="" owner="" owner_pid=""
  for _ in {1..100}; do
    kill -0 "$ime"
    if pair=$(dbus_owner_and_pid) &&
      timeout 5 gdbus introspect --session --dest org.fcitx.Fcitx5 --object-path /openless >openless-api 2>/dev/null &&
      grep -q SetHotkeyRaw openless-api; then
      read -r owner owner_pid <<<"$pair"
      break
    fi
    sleep .1
  done
  [[ -n "$owner" ]] || { echo "Timed out waiting for fcitx5 /openless interface" >&2; return 1; }
  test "$owner_pid" = "$ime"
  python3 check.py maps "$ime" "$addon_so"
  printf -v "$out_owner_var" '%s' "$owner"
  printf -v "$out_pid_var" '%s' "$ime"
}

stop_fcitx() {
  local ime=$1
  kill -TERM "$ime"
  for _ in {1..50}; do
    kill -0 "$ime" 2>/dev/null || break
    sleep .1
  done
  if kill -0 "$ime" 2>/dev/null; then
    echo "fcitx5 (pid $ime) did not exit after SIGTERM" >&2
    return 1
  fi
  wait "$ime" || true
  wait_no_fcitx
}

openbox >wm.log 2>&1 &
pulseaudio -n --daemonize=no --exit-idle-time=-1 -L module-native-protocol-unix \
  -L 'module-null-sink sink_name=ol_qa' >pulse.log 2>&1 &
ready=0
for _ in {1..60}; do
  if xprop -root _NET_SUPPORTING_WM_CHECK 2>/dev/null | grep -q 'window id' && pactl info >/dev/null 2>&1; then
    ready=1
    break
  fi
  sleep .1
done
(( ready )) || { echo "Timed out waiting for openbox/pulseaudio" >&2; exit 1; }

wait_no_fcitx
python3 check.py grab free

"$app" --minimized >app.log 2>&1 &
app_pid=$!
wait_status x11

timeout 5 "$app" ctl config call update_setting_fields \
  <<<'{"edits":{"/dictationHotkey":{"primary":"F9","modifiers":[]}}}' >setting.json
python3 check.py setting setting.json

grab_ok=0
for _ in {1..80}; do
  kill -0 "$app_pid"
  if python3 check.py grab grabbed 2>/dev/null; then
    grab_ok=1
    break
  fi
  sleep .1
done
(( grab_ok )) || { python3 check.py grab grabbed; }
wait_status x11
wait_no_fcitx
test ! -e "$fcitx_conf"

# Round 1: X11 -> Fcitx5
start_fcitx ime-1.log owner1 ime1
wait_status fcitx5
pair=$(dbus_owner_and_pid)
read -r cur_owner cur_pid <<<"$pair"
test "$cur_owner" = "$owner1" && test "$cur_pid" = "$ime1"
python3 check.py maps "$ime1" "$addon_so"
python3 check.py grab free
python3 check.py conf "$fcitx_conf"

# Round 1 -> Round 2: Fcitx5 -> X11
stop_fcitx "$ime1"
wait_status x11
wait_no_fcitx
python3 check.py grab grabbed
rm -f "$fcitx_conf"

# Round 2: X11 -> Fcitx5 (must receive fresh config on the new D-Bus owner)
start_fcitx ime-2.log owner2 ime2
test "$owner2" != "$owner1"
wait_status fcitx5
pair=$(dbus_owner_and_pid)
read -r cur_owner cur_pid <<<"$pair"
test "$cur_owner" = "$owner2" && test "$cur_pid" = "$ime2"
python3 check.py maps "$ime2" "$addon_so"
python3 check.py grab free
python3 check.py conf "$fcitx_conf"

timeout 6 "$app" ctl quit
exited=0
for _ in {1..100}; do
  if ! kill -0 "$app_pid" 2>/dev/null; then
    exited=1
    break
  fi
  sleep .1
done
(( exited )) || { echo "OpenLess (pid $app_pid) did not exit after ctl quit" >&2; exit 1; }
wait "$app_pid"
stop_fcitx "$ime2"
echo "PASS #1685 hotkey ownership handoff: X11 -> Fcitx5 -> X11 -> Fcitx5"
TEST
