"""A fake accessibility bus for tools/e2e/ibus.sh: it owns `org.a11y.Bus` on the session bus, object `/org/a11y/bus`, interface
`org.a11y.Status` (properties `IsEnabled` and `ScreenReaderEnabled`), as the AT-SPI registry does. The test says what a screen reader
does by writing 1 or 0 to `<folder>/set`; this program then changes the property and emits `PropertiesChanged`, as Orca's switch does.

  python3 a11y_bus.py <folder>          writes <folder>/ready once the name is owned, and <folder>/asked when the property is read
"""
import os
import sys

import gi

gi.require_version('Gio', '2.0')
from gi.repository import Gio, GLib  # noqa: E402

folder = sys.argv[1]
os.makedirs(folder, exist_ok=True)
XML = """<node><interface name='org.a11y.Status'>
  <property name='IsEnabled' type='b' access='readwrite'/>
  <property name='ScreenReaderEnabled' type='b' access='readwrite'/>
</interface></node>"""
state = {'screen_reader': False}


def touch(name):
    with open(os.path.join(folder, name), 'w') as f:
        f.write('1')


def get_property(connection, sender, path, interface, name):
    touch('asked')
    return GLib.Variant('b', state['screen_reader'] if name == 'ScreenReaderEnabled' else True)


def no_method(*args):
    return None


def on_bus(connection, name):
    info = Gio.DBusNodeInfo.new_for_xml(XML)
    connection.register_object('/org/a11y/bus', info.interfaces[0], no_method, get_property, None)
    last = {'v': None}

    def look():
        try:
            with open(os.path.join(folder, 'set')) as f:
                v = f.read().strip() == '1'
        except OSError:
            return True
        if v != last['v']:
            last['v'] = v
            state['screen_reader'] = v
            connection.emit_signal(
                None, '/org/a11y/bus', 'org.freedesktop.DBus.Properties', 'PropertiesChanged',
                GLib.Variant('(sa{sv}as)', ('org.a11y.Status', {'ScreenReaderEnabled': GLib.Variant('b', v)}, [])))
        return True

    GLib.timeout_add(100, look)


def on_name(connection, name):
    touch('ready')


Gio.bus_own_name(Gio.BusType.SESSION, 'org.a11y.Bus', Gio.BusNameOwnerFlags.NONE, on_bus, on_name, None)
GLib.MainLoop().run()
