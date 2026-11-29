"""A GTK 4 entry for tools/e2e/ibus-apps.sh, like gtk_box.py: `<out>/text`, `<out>/preedit`, `<out>/ready`.

  python3 gtk4_box.py <out folder> [--password]
"""
import os
import sys

import gi

gi.require_version('Gtk', '4.0')
gi.require_version('Graphene', '1.0')
from gi.repository import GLib, Graphene, Gtk  # noqa: E402

out = sys.argv[1]
password = '--password' in sys.argv[2:]
os.makedirs(out, exist_ok=True)


def write(name, text):
    tmp = os.path.join(out, name + '.tmp')
    with open(tmp, 'w', encoding='utf-8') as f:
        f.write(text)
    os.replace(tmp, os.path.join(out, name))


def activate(app):
    win = Gtk.ApplicationWindow(application=app, title='Grayling test box')
    win.set_default_size(420, 100)
    entry = Gtk.Entry()
    entry.set_margin_top(24)
    entry.set_margin_bottom(24)
    entry.set_margin_start(20)
    entry.set_margin_end(20)
    if password:
        entry.set_visibility(False)
        entry.set_input_purpose(Gtk.InputPurpose.PASSWORD)
    entry.connect('changed', lambda e: write('text', e.get_text()))
    # The entry delegates to a Gtk.Text, which is what has the pre-edit.
    entry.get_delegate().connect('preedit-changed', lambda w, s: write('preedit', s))
    if '--two' in sys.argv[2:]:
        # A second box in the same window; `<out>/layout`: where the two are in the window's coordinates.
        entry2 = Gtk.Entry()
        entry2.set_margin_bottom(24)
        entry2.set_margin_start(20)
        entry2.set_margin_end(20)
        entry2.connect('changed', lambda e: write('text2', e.get_text()))
        column = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        column.append(entry)
        column.append(entry2)
        win.set_child(column)
        win.set_default_size(420, 170)

        def layout():
            def centre(w):
                ok, p = w.compute_point(win, Graphene.Point().init(w.get_width() / 2, w.get_height() / 2))
                return p.x, p.y
            a, b = centre(entry), centre(entry2)
            write('layout', '%d %d %d %d %d %d' % (a[0], a[1], b[0], b[1], entry.get_height(), entry2.get_height()))
            return False

        GLib.timeout_add(600, layout)
    else:
        win.set_child(entry)
    write('text', '')
    write('preedit', '')
    win.present()
    entry.grab_focus()
    GLib.timeout_add(500, lambda: write('ready', 'yes') and False)


app = Gtk.Application(application_id='org.grayling.TestBox4')
app.connect('activate', activate)
app.run([])
