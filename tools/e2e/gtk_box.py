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
win.add(widget)
win.show_all()
write('text', '')
write('preedit', '')
widget.grab_focus()


# Ready once the window is on the screen (the script then gives it the X focus: there is no window manager to do it).
win.connect('map-event', lambda w, e: GLib.timeout_add(200, lambda: write('ready', 'yes') and False))
Gtk.main()
