"""A GTK 4 entry for tools/e2e/ibus-apps.sh, like gtk_box.py: `<out>/text`, `<out>/preedit`, `<out>/ready`.

  python3 gtk4_box.py <out folder> [--password]
"""
import os
import sys

import gi

gi.require_version('Gtk', '4.0')
from gi.repository import GLib, Gtk  # noqa: E402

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
    win.set_child(entry)
    write('text', '')
    write('preedit', '')
    win.present()
    entry.grab_focus()
    GLib.timeout_add(500, lambda: write('ready', 'yes') and False)


app = Gtk.Application(application_id='org.grayling.TestBox4')
app.connect('activate', activate)
app.run([])
