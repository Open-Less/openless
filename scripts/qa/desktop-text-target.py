"""External GTK text field for the isolated Linux desktop journey."""
import gi

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk


def record(entry):
    print(entry.get_text(), flush=True)


window = Gtk.Window(title="OpenLess QA editor")
field = Gtk.Entry()
field.set_text("Before: ")
field.connect("changed", record)
window.add(field)
window.connect("destroy", Gtk.main_quit)
window.show_all()
field.grab_focus()
field.set_position(-1)
record(field)
Gtk.main()
