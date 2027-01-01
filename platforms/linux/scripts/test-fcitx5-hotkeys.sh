#!/usr/bin/env bash
# Run after building platforms/linux/fcitx5-plugin. This D-Bus and X11 session
# cannot affect the user's running input method, desktop or configuration.
set -euo pipefail
sandbox=$(mktemp -d)
trap 'rm -rf "$sandbox"' EXIT
addon=$(realpath "$1")
test -s "$addon/libopenless.so" && test -s "$addon/openless.conf"
env -i PATH="$PATH" HOME="$sandbox" LC_ALL=C.UTF-8 XDG_RUNTIME_DIR="$sandbox" \
  ADDON="$addon" \
  FCITX_ADDON_DIRS="$addon:$(pkg-config --variable=libdir Fcitx5Core)/fcitx5" timeout 40 dbus-run-session -- \
  xvfb-run -a bash -euo pipefail <<'FTEST'
cd "$HOME"
cleanup() {
  rc=$?
  if [ "$rc" -ne 0 ]; then tail -25 ime.log; fi
  for job in $(jobs -pr);do kill "$job" 2>/dev/null || true;done
  wait || true
}
trap cleanup EXIT
mkdir -p .config/fcitx5/conf .local/share/fcitx5/addon
cp "$ADDON/openless.conf" .local/share/fcitx5/addon/
call() {
   local member=$1
   shift
   timeout 5 gdbus call --session --dest org.fcitx.Fcitx5 --object-path /openless --method "org.fcitx.Fcitx.OpenLess1.$member" "$@"
}
launch() {
  fcitx5 -D --disable classicui,notifications >ime.log 2>&1 &
  ime=$!
  for i in {1..60};do
    kill -0 "$ime"
    if gdbus call --session --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus --method org.freedesktop.DBus.NameHasOwner org.fcitx.Fcitx5 |grep -q true && gdbus introspect --session --dest org.fcitx.Fcitx5 --object-path /openless >openless-api 2>/dev/null && grep -q SetHotkeyRaw openless-api; then break;fi
    sleep .1
  done
  grep -m1 libopenless /proc/"$ime"/maps
  grep -q "$ADDON/libopenless.so" /proc/"$ime"/maps
  grep -q SetHotkeyRaw openless-api
  if grep -Eq 'SetCustomDictationTrigger|SetHotkey[[:space:]]*\(' openless-api; then exit 1; fi
}
launch
cat >actions.py <<'RUN_PY'
import dbus, sys, time
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib
DBusGMainLoop(set_as_default=True)
bus=dbus.SessionBus()
svc="org.fcitx.Fcitx5"
im=dbus.Interface(bus.get_object(svc,'/org/freedesktop/portal/inputmethod'), 'org.fcitx.Fcitx.InputMethod1')
icpath,_=im.CreateInputContext([("program","openless-test"),("display","x11:")])
raw=bus.get_object(svc,icpath)
ic=dbus.Interface(raw,'org.fcitx.Fcitx.InputContext1')
addon=dbus.Interface(bus.get_object(svc,"/openless"),'org.fcitx.Fcitx.OpenLess1')
seen=[]
def collect(sym,states,down,kind):
    seen.append((str(kind),int(sym),int(states),bool(down)))
bus.add_signal_receiver(collect, dbus_interface='org.fcitx.Fcitx.OpenLess1', path='/openless', member_keyword="kind")
loop=GLib.MainContext.default()
def flush():
    while loop.pending(): loop.iteration(False)
def key(sym,code,mod=0,down=True):
    res=ic.ProcessKeyEvent(sym,code,mod,not down,int(time.monotonic()*1000)%2**32)
    flush()
    return bool(res)
ic.FocusIn()
flush()
F13, CTRL, SHIFT = 0xffca, 0xffe4, 0xffe1
press = ("DictationKeyEvent", True)
release = ("DictationKeyEvent", False)
cancel = ("DictationKeyCombined", True)


def expect(*expected):
    # A synchronous reply from the same D-Bus owner fences earlier signals.
    ic.FocusIn()
    flush()
    dictation = [(member, sym, states, down) for member, sym, states, down in seen if member.startswith("Dictation")]
    for member, sym, states, down in dictation:
        if member == "DictationKeyCombined":
            assert (sym, states, down) == (0, 0, True), seen
    actual = [(member, down) for member, _, _, down in dictation]
    assert actual == list(expected), (seen, expected)
    seen.clear()


def expect_kind(kind, *expected):
    ic.FocusIn()
    flush()
    actual = [down for member, _, _, down in seen if member == kind]
    assert actual == list(expected), (kind, seen, expected)
    seen.clear()


def assert_translation(*expected):
    ic.FocusIn()
    flush()
    actual = [v for v in seen if v[0] == "TranslationModifierEvent"]
    wanted = [("TranslationModifierEvent", sym, states, down) for sym, states, down in expected]
    assert actual == wanted, (seen, wanted)


if len(sys.argv) == 1:
    addon.SetQaHotkeyRaw(72, 4)
    addon.SetTranslationHotkeyRaw(SHIFT, 0)
    addon.SetHotkeyRaw(CTRL, 0)
    assert not key(CTRL, 105)
    key(CTRL, 105, 4 | (1 << 31))
    assert not key(CTRL, 105, 4, False)
    expect(press, release)
    assert not any([
        key(CTRL, 105), key(118, 55, 4), key(118, 55, 4, False),
        key(CTRL, 105, 4, False),
    ])
    expect(press, cancel, release)
    # Two distinct key downs with a lost key-up must interrupt the first tap.
    key(CTRL, 105)
    key(CTRL, 105)
    key(CTRL, 105, 4, False)
    expect(press, cancel, release, press, release)
    # A second modifier by itself can be an input-method switch.
    key(CTRL, 105)
    key(0xffe9, 64, 4)
    key(0xffe9, 64, 4 | 8, False)
    key(CTRL, 105, 4, False)
    expect(press, cancel, release)
    # The configured translation companion is the sole allowed Shift tap and
    # must emit the configured zero states instead of the held dictation mask.
    key(CTRL, 105)
    key(SHIFT, 50, 4)
    key(SHIFT, 50, 4 | 1 | (1 << 31))
    key(SHIFT, 50, 5, False)
    key(CTRL, 105, 4, False)
    assert_translation((SHIFT, 0, True), (SHIFT, 0, False))
    expect(press, release)
    key(CTRL, 105)
    key(SHIFT, 50, 4)
    key(65, 38, 5)
    key(65, 38, 5, False)
    key(SHIFT, 50, 5, False)
    key(CTRL, 105, 4, False)
    assert_translation((SHIFT, 0, True), (0, 0, False))
    expect(press, cancel, release)
    key(CTRL, 105)
    key(SHIFT, 50, 4)
    ic.FocusOut()
    assert_translation((SHIFT, 0, True), (0, 0, False))
    expect(press, cancel, release)
    addon.SetTranslationHotkeyRaw(0, 0)
    key(CTRL, 105)
    key(SHIFT, 50, 4)
    key(SHIFT, 50, 5, False)
    key(CTRL, 105, 4, False)
    assert_translation()
    expect(press, cancel, release)
    addon.SetTranslationHotkeyRaw(SHIFT, 0)
    key(CTRL, 105)
    ic.FocusOut()
    expect(press, cancel, release)
    # Companion key + FocusOut must emit Combined(0,0,True) only once.
    key(CTRL, 105)
    key(118, 55, 4)
    ic.FocusOut()
    expect(press, cancel, release)
    # Right Alt matches ISO_Level3_Shift (AltGr) without swallowing AltGr+char,
    # and AltGr+Shift must not misfire bare Shift translation.
    ALT_R, ALTGR, MOD5, EURO = 0xffea, 0xfe03, 0x80, 0x20ac
    ALT_BIT, CTRL_BIT, SHIFT_R = 0x08, 0x04, 0xffe2
    addon.SetHotkeyRaw(ALT_R, 0)
    assert not key(ALTGR, 108, 0)
    assert not key(EURO, 26, MOD5)
    assert not key(EURO, 26, MOD5, False)
    assert not key(ALTGR, 108, MOD5, False)
    assert_translation()
    expect(press, cancel, release)
    assert not key(SHIFT, 50, MOD5)
    assert not key(SHIFT, 50, MOD5, False)
    expect_kind("TranslationModifierEvent")
    # Held RightAlt dictation + bare Shift (Mod5, Alt, Alt|Mod5, CapsLock, RightShift)
    # must emit zero states on both press and release without cancelling dictation.
    for mod in (MOD5, ALT_BIT, ALT_BIT | MOD5, MOD5 | 0x02):
        assert not key(ALTGR, 108, 0)
        assert not key(SHIFT, 50, mod)
        assert not key(SHIFT, 50, mod | 1 | (1 << 31))
        assert not key(SHIFT, 50, mod | 1, False)
        assert not key(ALTGR, 108, mod, False)
        assert_translation((SHIFT, 0, True), (SHIFT, 0, False))
        expect(press, release)
    assert not key(ALTGR, 108, 0)
    assert not key(SHIFT_R, 62, MOD5)
    assert not key(SHIFT_R, 62, MOD5 | 1, False)
    assert not key(ALTGR, 108, MOD5, False)
    assert_translation((SHIFT, 0, True), (SHIFT, 0, False))
    expect(press, release)
    # Releasing held RightAlt before Shift still pairs the zero-state release.
    assert not key(ALTGR, 108, 0)
    assert not key(SHIFT, 50, MOD5)
    assert not key(ALTGR, 108, MOD5, False)
    assert not key(SHIFT, 50, 1, False)
    assert_translation((SHIFT, 0, True), (SHIFT, 0, False))
    expect(press, release)
    # Companion interruption, extra modifier rejection, and missed Shift release.
    assert not key(ALTGR, 108, 0)
    assert not key(SHIFT, 50, MOD5)
    assert not key(65, 38, MOD5 | 1)
    assert not key(65, 38, MOD5 | 1, False)
    assert not key(SHIFT, 50, MOD5 | 1, False)
    assert not key(ALTGR, 108, MOD5, False)
    assert_translation((SHIFT, 0, True), (0, 0, False))
    expect(press, cancel, release)
    assert not key(ALTGR, 108, 0)
    assert not key(SHIFT, 50, MOD5 | CTRL_BIT)
    assert not key(SHIFT, 50, MOD5 | CTRL_BIT | 1, False)
    assert not key(ALTGR, 108, MOD5, False)
    assert_translation()
    expect(press, cancel, release)
    assert not key(ALTGR, 108, 0)
    assert not key(SHIFT, 50, MOD5)
    assert not key(SHIFT, 50, MOD5)
    assert not key(SHIFT, 50, MOD5 | 1, False)
    assert not key(ALTGR, 108, MOD5, False)
    assert_translation((SHIFT, 0, True), (0, 0, False), (SHIFT, 0, True), (SHIFT, 0, False))
    expect(press, release)
    # Custom multi-key translation combos retain their configured states,
    # including level-applied Shift+symbol and modifier-released-first key-up.
    addon.SetTranslationHotkeyRaw(ord(";"), CTRL_BIT | 1)
    assert not key(ord(":"), 47, CTRL_BIT)
    assert not key(ord(":"), 47, CTRL_BIT | (1 << 31))
    assert not key(ord(";"), 47, 0, False)
    assert_translation((ord(";"), CTRL_BIT | 1, True), (ord(";"), CTRL_BIT | 1, False))
    seen.clear()
    assert not key(ord(":"), 47, CTRL_BIT)
    ic.FocusOut()
    assert_translation((ord(";"), CTRL_BIT | 1, True), (0, 0, False))
    seen.clear()
    ic.FocusIn()
    addon.SetTranslationHotkeyRaw(ord("t"), CTRL_BIT | ALT_BIT)
    assert not key(ord("T"), 28, CTRL_BIT | ALT_BIT)
    assert not key(97, 38, CTRL_BIT | ALT_BIT)
    assert not key(97, 38, CTRL_BIT | ALT_BIT, False)
    assert not key(ord("t"), 28, 0, False)
    assert_translation((ord("t"), CTRL_BIT | ALT_BIT, True), (ord("t"), CTRL_BIT | ALT_BIT, False))
    seen.clear()
    # Held Ctrl dictation + bare RightAlt translation (arriving as AltGr) sends zero states.
    addon.SetHotkeyRaw(CTRL, 0)
    addon.SetTranslationHotkeyRaw(ALT_R, 0)
    assert not key(CTRL, 105)
    assert not key(ALTGR, 108, CTRL_BIT)
    assert not key(ALTGR, 108, CTRL_BIT | MOD5, False)
    assert not key(CTRL, 105, CTRL_BIT, False)
    assert_translation((ALT_R, 0, True), (ALT_R, 0, False))
    expect(press, release)
    addon.SetTranslationHotkeyRaw(SHIFT, 0)
    # Shift typing, losing focus and a clean tap have different terminal edges.
    assert not key(SHIFT, 50)
    assert not key(65, 38, 1)
    assert not key(65, 38, 1, False)
    assert not key(SHIFT, 50, 1, False)
    flush()
    assert [v for v in seen if v[0] == "TranslationModifierEvent"] == [
        ("TranslationModifierEvent", SHIFT, 0, True), ("TranslationModifierEvent", 0, 0, False)
    ], seen
    seen.clear()
    assert not key(SHIFT, 50)
    ic.FocusOut()
    flush()
    assert seen[-1] == ("TranslationModifierEvent", 0, 0, False), seen
    seen.clear()
    ic.FocusIn()
    assert not key(SHIFT, 50)
    assert not key(SHIFT, 50, 1, False)
    flush()
    assert seen[-1] == ("TranslationModifierEvent", SHIFT, 0, False), seen
    seen.clear()
    # Action combos: modifier released before primary still pairs release and consumes repeat.
    assert key(72, 43, 4)
    assert key(104, 43, 1 << 31)
    assert key(104, 43, 0, False)
    expect_kind("QaShortcutEvent", True, False)
    addon.SetQuickNoteHotkeyRaw(110, 4)
    assert key(110, 57, 4)
    assert key(110, 57, 0, False)
    expect_kind("QuickNoteEvent", True, False)
    addon.SetSelectionPolishHotkeyRaw(120, 4)
    assert key(120, 53, 4)
    assert key(120, 53, 0, False)
    expect_kind("SelectionPolishEvent", True, False)
    addon.SetOpenAppHotkeyRaw(111, 4)
    assert key(111, 32, 4)
    ic.FocusOut()
    assert not key(111, 32, 0, False)
    expect_kind("OpenAppEvent", True, False)
    addon.SetHotkeyRaw(CTRL, 0)
    key(CTRL, 105)
    addon.SetHotkeyRaw(F13, 0)
    expect(press, cancel, release)
assert key(F13, 191)
assert key(F13, 191, 0, False)
expect(press, release)
# Observe the actual client signal. A successful D-Bus reply alone is not proof
# of insertion and a substring match would miss a nested second copy.
committed = []
ic.connect_to_signal("CommitString", lambda text: committed.append(str(text)))
body = "Implement parse_path(原文)\n\n1. Keep a/b\n2. 末尾甲乙丙"
ic.FocusIn()
flush()
ticket = "hotkey-commit"
assert addon.CaptureFocusedDictationTarget(ticket) in (1, 2)
assert addon.CommitDictationTarget(ticket, body) == 1
assert addon.CancelDictationTarget(ticket)
assert addon.CommitDictationTarget(ticket, body) == 0
flush()
assert committed == [body], committed
parts = addon.GetFocusedSurroundingText().split("\x1f", 4)
assert len(parts) == 5 and (parts[0] == "0" or int(parts[2]) <= len(parts[4]))
assert not addon.GetSelectionText()
ic.DestroyIC()
RUN_PY
python3 actions.py
kill -TERM "$ime"
wait "$ime" || true
launch
python3 actions.py after-restart
for field in QaRawSym=72 QaRawStates=4 TranslationRawSym=65505 TriggerRawSym=65482; do
  grep -Fx "$field" .config/fcitx5/conf/openless.conf
done
if grep -q 'combined with sym=' ime.log; then exit 1; fi
echo 'PASS native Fcitx5 repeat, combination, scrubbed cancel, AltGr/Mod5, action release, focus loss, reconfiguration and restart'
FTEST
