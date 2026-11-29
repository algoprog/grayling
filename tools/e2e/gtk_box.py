"""A GTK 3 text box for tools/e2e/ibus.sh: one window with an entry (or a text view) that uses the input method named by GTK_IM_MODULE.
It writes what it holds to files, so that the script can read it back: `<out>/text` (the text, after every change), `<out>/preedit`
(what the input method shows as pre-edit, after every change) and `<out>/ready` (once, when the window is on the screen). Nothing else.

  python3 gtk_box.py <out folder> [--textview] [--password] [--pin] [--private]
"""
import os
import sys

import gi

gi.require_version('Gtk', '3.0')
from gi.repository import GLib, Gtk  # noqa: E402

out = sys.argv[1]
flags = set(sys.argv[2:])
os.makedirs(out, exist_ok=True)


import time

T0 = time.monotonic()


def event(kind, text):
    """`<out>/events.log`: every change of the text (T) and of the pre-edit (P), in the order they happened, as JSON lines."""
    import json
    with open(os.path.join(out, 'events.log'), 'a', encoding='utf-8') as f:
        f.write(json.dumps({'ms': round((time.monotonic() - T0) * 1000), 'k': kind, 'v': text}, ensure_ascii=False) + '\n')


def write(name, text):
    if name in ('text', 'preedit'):
        event('T' if name == 'text' else 'P', text)
    tmp = os.path.join(out, name + '.tmp')
    with open(tmp, 'w', encoding='utf-8') as f:
        f.write(text)
    os.replace(tmp, os.path.join(out, name))


win = Gtk.Window(title='Grayling test box')
win.set_size_request(360, 100)
win.set_resizable(False)
win.connect('destroy', Gtk.main_quit)

if '--textview' in flags:
    box = Gtk.TextView()
    box.set_wrap_mode(Gtk.WrapMode.WORD)
    buf = box.get_buffer()
    buf.connect('changed', lambda b: write('text', b.get_text(b.get_start_iter(), b.get_end_iter(), False)))
    box.connect('preedit-changed', lambda w, s: write('preedit', s))
    widget = box
else:
    box = Gtk.Entry()
    box.connect('changed', lambda e: write('text', e.get_text()))
    box.connect('preedit-changed', lambda e, s: write('preedit', s))
    if '--password' in flags:
        box.set_visibility(False)
        box.set_input_purpose(Gtk.InputPurpose.PASSWORD)
    if '--pin' in flags:
        box.set_input_purpose(Gtk.InputPurpose.PIN)
    if '--private' in flags:
        box.set_input_hints(Gtk.InputHints.PRIVATE)
    widget = box

widget.set_margin_top(24)
widget.set_margin_start(20)
widget.set_margin_end(20)
widget.set_margin_bottom(24)
if '--two' in flags:
    # A second box in the same window (tools/e2e/ibus-apps.sh: "another box of the window is clicked"); `<out>/layout` says where the two are, in the window's own coordinates.
    box2 = Gtk.Entry()
    box2.set_margin_start(20)
    box2.set_margin_end(20)
    box2.set_margin_bottom(24)
    box2.connect('changed', lambda e: write('text2', e.get_text()))
    column = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
    column.pack_start(widget, False, False, 0)
    column.pack_start(box2, False, False, 0)
    win.set_size_request(360, 170)
    win.add(column)
else:
    win.add(widget)
win.show_all()


def write_layout():
    if '--two' in flags:
        a = widget.translate_coordinates(win, widget.get_allocated_width() // 2, widget.get_allocated_height() // 2)
        b = box2.translate_coordinates(win, box2.get_allocated_width() // 2, box2.get_allocated_height() // 2)
        write('layout', '%d %d %d %d %d %d' % (a[0], a[1], b[0], b[1], widget.get_allocated_height(), box2.get_allocated_height()))
    return False


GLib.timeout_add(600, write_layout)
write('text', '')
write('preedit', '')
widget.grab_focus()


# Ready once the window is on the screen (the script then gives it the X focus: there is no window manager to do it).
win.connect('map-event', lambda w, e: GLib.timeout_add(200, lambda: write('ready', 'yes') and False))
Gtk.main()
