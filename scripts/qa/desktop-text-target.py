"""Host a real GTK field outside the desktop launcher and its descendants."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile

import gi

gi.require_version("Gtk", "3.0")
from gi.repository import GLib, Gtk


def record(entry):
    with changes.open("a", encoding="utf-8") as output:
        print(entry.get_text(), file=output)


def check_runner():
    if runner.poll() is None:
        return True
    Gtk.main_quit()
    return False


with tempfile.TemporaryDirectory(prefix="openless-gtk-") as directory:
    changes = Path(directory) / "field.txt"
    window = Gtk.Window(title="OpenLess QA editor")
    field = Gtk.Entry()
    field.set_text("Before: ")
    field.connect("changed", record)
    window.add(field)
    window.show_all()
    field.grab_focus()
    field.set_position(-1)
    record(field)
    env = {**os.environ, "OPENLESS_QA_FIELD": str(changes)}
    # A bare Xvfb server displays transparent ARGB surfaces as black rectangles.
    with subprocess.Popen(["xcompmgr", "-n"]) as compositor:
        try:
            with subprocess.Popen(sys.argv[1:], env=env) as runner:
                GLib.timeout_add(100, check_runner)
                Gtk.main()
                assert compositor.poll() is None, "X11 compositor exited during the journey"
                sys.exit(runner.wait())
        finally:
            compositor.terminate()
