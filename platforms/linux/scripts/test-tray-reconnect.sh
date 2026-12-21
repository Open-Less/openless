#!/usr/bin/env bash
# Real StatusNotifierItem and GPUI on a private bus/display. The watcher is
# deliberately absent at launch and replaced while the desktop app is alive.
set -euo pipefail
app=$(realpath "$1")
test -x "$app"
home=$(mktemp -d)
trap 'rm -rf -- "$home"' EXIT
env -i PATH=/usr/bin:/bin LANG=C.UTF-8 HOME="$home" XDG_RUNTIME_DIR="$home" \
  OPENLESS_DATA_DIR="$home/data" ALSA_CONFIG_PATH=/dev/null \
  timeout 70 dbus-run-session -- xvfb-run -a -s '-screen 0 1440x990x24' \
  /usr/bin/python3 - "$app" <<'PY'
import dbus, dbus.service, json, os, subprocess, sys, time
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib

DBusGMainLoop(set_as_default=True)
watcher = "org.kde.StatusNotifierWatcher"
props = "org.freedesktop.DBus.Properties"

class Panel(dbus.service.Object):
    def __init__(self):
        self.bus = dbus.SessionBus(private=True)
        self.bus.set_exit_on_disconnect(False)
        self.items = []
        super().__init__(self.bus, "/StatusNotifierWatcher")
        self.bus.request_name(watcher)

    @dbus.service.method(watcher, in_signature="s")
    def RegisterStatusNotifierItem(self, name):
        self.items.append(str(name))

    @dbus.service.method(props, in_signature="ss", out_signature="v")
    def Get(self, interface, key):
        assert (interface, key) == (watcher, "RegisteredStatusNotifierItems")
        return dbus.Array(self.items, signature="s")

    @dbus.service.signal(watcher)
    def StatusNotifierHostRegistered(self): pass

def wait(test, description):
    deadline = time.monotonic() + 10
    context = GLib.MainContext.default()
    while time.monotonic() < deadline:
        assert app.poll() is None, "desktop exited early"
        while context.pending():
            context.iteration(False)
        if test(): return
        time.sleep(.05)
    raise AssertionError(description)

def registered(expected):
    status = subprocess.run([sys.argv[1], "ctl", "status", "--json"],
                            capture_output=True, timeout=4)
    return status.returncode == 0 and json.loads(status.stdout)["presentation"]["tray"] is expected

def visible():
    return subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "^OpenLess$"],
                          stdout=subprocess.DEVNULL).returncode == 0

os.chdir(os.environ["HOME"])
wm = subprocess.Popen(["openbox"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
log = open("app.log","wb")
app = subprocess.Popen([sys.argv[1],"--minimized"],stdout=log,stderr=log)
try:
    wait(lambda: registered(False), "reported a tray without a watcher")
    first = Panel()
    wait(lambda: first.items and registered(True), "no registration on late watcher")
    name = first.items[0]
    first.bus.close()
    wait(lambda: registered(False), "stale registration after disconnect")
    second = Panel()
    wait(lambda: name in second.items and registered(True), "not re-registered")
    second.items.clear()
    second.StatusNotifierHostRegistered()
    wait(lambda: name in second.items, "host lost the item")
    item = second.bus.get_object(name, "/StatusNotifierItem")
    info = item.GetAll("org.kde.StatusNotifierItem", dbus_interface=props, timeout=3)
    assert str(info["Menu"]) == "/MenuBar"
    menu = dbus.Interface(second.bus.get_object(name, info["Menu"]), "com.canonical.dbusmenu")
    revision, root = menu.GetLayout(0, -1, dbus.Array([], signature="s"), timeout=3)
    assert {1, 3, 5, 6}.issubset(node[0] for node in root[2])
    item.Activate(0,0,dbus_interface="org.kde.StatusNotifierItem", timeout=3)
    wait(visible, "activation did not show the window")
    menu.Event(5, "clicked", dbus.Int32(0), 0, timeout=3)
    assert app.wait(timeout=8) == 0
    print("PASS tray reconnect, menu, activation and quit")
finally:
    for p in [app, wm]:
        if p.poll() is None:
            p.terminate()
            try:
                p.wait(timeout=4)
            except subprocess.TimeoutExpired:
                p.kill()
                p.wait()
    log.close()
    if sys.exc_info()[0]:
        print(open("app.log").read()[-1200:], file=sys.stderr)
PY
