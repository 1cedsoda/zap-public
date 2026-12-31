"""org.a11y.Bus of a private session (session.sh): names the AT-SPI bus and says that a screen reader is on,
which is what at-spi-bus-launcher does on a desktop (it can only start a bus from /usr/bin/dbus-daemon)."""

import os

import gi

gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib  # noqa: E402

XML = """<node>
<interface name="org.a11y.Bus">
  <method name="GetAddress"><arg type="s" direction="out"/></method>
</interface>
<interface name="org.a11y.Status">
  <property name="IsEnabled" type="b" access="readwrite"/>
  <property name="ScreenReaderEnabled" type="b" access="readwrite"/>
</interface>
</node>"""


def call(_bus, _sender, _path, _interface, _method, _args, invocation):
    invocation.return_value(GLib.Variant("(s)", (os.environ["AT_SPI_BUS_ADDRESS"],)))


def get(_bus, _sender, _path, _interface, _name):
    return GLib.Variant("b", True)


def put(_bus, _sender, _path, _interface, _name, _value):
    return True


def acquired(bus, _name):
    for interface in Gio.DBusNodeInfo.new_for_xml(XML).interfaces:
        bus.register_object("/org/a11y/bus", interface, call, get, put)


loop = GLib.MainLoop()
Gio.bus_own_name(
    Gio.BusType.SESSION,
    "org.a11y.Bus",
    Gio.BusNameOwnerFlags.NONE,
    acquired,
    lambda *_: print("ready", flush=True),
    lambda *_: loop.quit(),
)
loop.run()
