"""Expose test controls for a real GTK3 entry on the private session bus."""

import dbus
import dbus.service
import gi
from dbus.mainloop.glib import DBusGMainLoop

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk

BUS_NAME = "org.openless.RealTextProbe"


class Probe(dbus.service.Object):
    def __init__(self):
        self.entry = Gtk.Entry()
        self.entry.set_text("原始 text")
        self.neutral = Gtk.Button(label="Unfocused editor")
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        box.pack_start(self.neutral, False, False, 0)
        box.pack_start(self.entry, False, False, 0)
        self.window = Gtk.Window(title="OpenLess GTK field fixture")
        self.window.add(box)
        self.window.set_focus(self.neutral)
        self.window.connect("destroy", Gtk.main_quit)
        self.window.show_all()

        self.bus_name = dbus.service.BusName(BUS_NAME, do_not_queue=True)
        super().__init__(self.bus_name, "/org/openless/Probe")

    @dbus.service.method(BUS_NAME, in_signature="", out_signature="b")
    def Ready(self):
        return self.neutral.has_focus()

    @dbus.service.method(BUS_NAME, in_signature="", out_signature="")
    def Focus(self):
        self.entry.grab_focus()
        self.entry.set_position(-1)
        if not self.entry.has_focus():
            raise dbus.exceptions.DBusException("GTK entry did not receive keyboard focus")

    @dbus.service.method(BUS_NAME, in_signature="", out_signature="s")
    def Text(self):
        return self.entry.get_text()

    @dbus.service.method(BUS_NAME, in_signature="s", out_signature="")
    def SetText(self, value):
        self.entry.set_text(value)

    @dbus.service.method(BUS_NAME, in_signature="", out_signature="")
    def CaretEnd(self):
        self.entry.set_position(-1)


if __name__ == "__main__":
    DBusGMainLoop(set_as_default=True)
    probe = Probe()
    Gtk.main()
