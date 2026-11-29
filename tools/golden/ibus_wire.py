"""Writes what the real libibus puts on the wire for the objects `grayling-ibus` sends (apps/ibus/tests/golden/wire.json), so that
`apps/ibus/tests/wire.rs` can check the Rust serialisation byte for byte. Run when the objects change:

  LIBIBUS=/path/to/libibus-1.0.so.5 python3 -I tools/golden/ibus_wire.py [--out apps/ibus/tests/golden/wire.json]

Needs libibus (any 1.5 release: the format only grows at the end) and python3-gi with the GLib/Gio typelibs. On Debian and Ubuntu:
`apt-get download libibus-1.0-5` and `dpkg -x` it anywhere, then set LD_LIBRARY_PATH to its lib folder and LIBIBUS to the library.
Each entry is a signal body (what GDBus sends) as D-Bus wire bytes in little endian, made by GDBus itself from libibus's GVariants.
"""
import argparse
import ctypes
import json
import os

import gi

gi.require_version('GLib', '2.0')
gi.require_version('Gio', '2.0')
from gi.repository import GLib, Gio  # noqa: E402

ap = argparse.ArgumentParser()
ap.add_argument('--out', default=os.path.join(os.path.dirname(__file__), '..', '..', 'apps', 'ibus', 'tests', 'golden', 'wire.json'))
a = ap.parse_args()

ibus = ctypes.CDLL(os.environ.get('LIBIBUS', 'libibus-1.0.so.5'))
glib = ctypes.CDLL('libglib-2.0.so.0')
gobj = ctypes.CDLL('libgobject-2.0.so.0')
P = ctypes.c_void_p
S = ctypes.c_char_p
U = ctypes.c_uint


def sig(fn, res, *args):
    fn.restype = res
    fn.argtypes = list(args)
    return fn


ibus_init = sig(ibus.ibus_init, None)
text_new = sig(ibus.ibus_text_new_from_string, P, S)
text_set_attrs = sig(ibus.ibus_text_set_attributes, None, P, P)
attr_new = sig(ibus.ibus_attribute_new, P, U, U, U, U)
attrs_new = sig(ibus.ibus_attr_list_new, P)
attrs_append = sig(ibus.ibus_attr_list_append, None, P, P)
prop_new = sig(ibus.ibus_property_new, P, S, U, P, S, P, ctypes.c_int, ctypes.c_int, U, P)
prop_symbol = sig(ibus.ibus_property_set_symbol, None, P, P)
props_new = sig(ibus.ibus_prop_list_new, P)
props_append = sig(ibus.ibus_prop_list_append, None, P, P)
comp_new = sig(ibus.ibus_component_new, P, S, S, S, S, S, S, S, S)
comp_add = sig(ibus.ibus_component_add_engine, None, P, P)
desc_type = sig(ibus.ibus_engine_desc_get_type, ctypes.c_size_t)
ser = sig(ibus.ibus_serializable_serialize_object, P, P)
g_object_new = gobj.g_object_new
g_object_new.restype = P
g_variant_size = sig(glib.g_variant_get_size, ctypes.c_size_t, P)
g_variant_data = sig(glib.g_variant_get_data, P, P)
g_variant_type = sig(glib.g_variant_get_type_string, S, P)
g_variant_print = sig(glib.g_variant_print, S, P, ctypes.c_int)
g_variant_ref_sink = sig(glib.g_variant_ref_sink, P, P)

ibus_init()


def text(s, attrs=()):
    t = text_new(s.encode())
    if attrs:
        al = attrs_new()
        for kind, value, start, end in attrs:
            attrs_append(al, attr_new(kind, value, start, end))
        text_set_attrs(t, al)
    return t


def gvariant(obj):
    """The libibus object as the GVariant libibus makes of it (a structure; a signal's 'v' argument wraps it once)."""
    v = g_variant_ref_sink(ser(obj))
    size = g_variant_size(v)
    data = ctypes.string_at(g_variant_data(v), size)
    inner = GLib.Variant.new_from_bytes(GLib.VariantType(g_variant_type(v).decode()), GLib.Bytes.new(data), True)
    return inner, g_variant_print(v, 1).decode()


def body_of(fmt, *args):
    """The D-Bus wire bytes of a signal body, as GDBus makes them."""
    m = Gio.DBusMessage.new_signal('/org/freedesktop/IBus/Engine/1', 'org.freedesktop.IBus.Engine', 'X')
    m.set_body(GLib.Variant(fmt, args))
    blob = m.to_blob(Gio.DBusCapabilityFlags.NONE)
    n = int.from_bytes(blob[4:8], 'little')
    return blob[len(blob) - n:], fmt


def entry(name, fmt, *args, printed=None):
    body, signature = body_of(fmt, *args)
    return {'name': name, 'signature': signature, 'body': body.hex(), 'print': printed}


out = []

# ---- IBusText with attributes: CommitText, UpdatePreeditText, UpdateAuxiliaryText
v, p = gvariant(text('héllo 😀 w'))
out.append(entry('commit_text', '(v)', v, printed=p))
v, p = gvariant(text('tions next', [(2, 0x7f7f7f, 0, 5), (2, 0xa8a8a8, 5, 10)]))
out.append(entry('preedit_grey', '(vubu)', v, 0, True, 0, printed=p))
if hasattr(ibus, 'ibus_attr_hint_new'):  # IBus 1.5.33 and later; older libraries refuse the type
    v, p = gvariant(text('tions next', [(2, 0x7f7f7f, 0, 5), (2, 0xa8a8a8, 5, 10), (4, 3, 0, 10)]))
    out.append(entry('preedit_grey_with_hint', '(vubu)', v, 0, True, 0, printed=p))
v, p = gvariant(text('Tab ⇥ definitely'))
out.append(entry('aux_chip', '(vb)', v, True, printed=p))
v, p = gvariant(text(''))
out.append(entry('empty_text', '(v)', v, printed=p))

# ---- the menu: IBusPropList of one IBusProperty with sub-properties
def prop(key, kind, label, state=0, sensitive=1, symbol='', sub=None, tooltip=''):
    pl = props_new()
    for s in sub or []:
        props_append(pl, s)
    pr = prop_new(key.encode(), kind, text(label), b'', text(tooltip), sensitive, 1, state, pl)
    if symbol:
        prop_symbol(pr, text(symbol))
    return pr


subs = [
    prop('grayling.enabled', 1, 'Suggestions', state=1),
    prop('grayling.pause', 1, 'Pause for an hour', sensitive=0),
    prop('grayling.learn', 1, 'Learning', state=1),
    prop('grayling.separator', 4, ''),
    prop('grayling.settings', 0, 'Settings…'),
]
menu = prop('grayling', 3, 'Grayling', symbol='G', sub=subs, tooltip='Grayling: suggestions as you type')
pl = props_new()
props_append(pl, menu)
v, p = gvariant(pl)
out.append(entry('register_properties', '(v)', v, printed=p))
v, p = gvariant(menu)
out.append(entry('update_property', '(v)', v, printed=p))

# ---- the engine description and the component
def desc(**kw):
    args = [desc_type()]
    for k, val in kw.items():
        args.append(k.replace('_', '-').encode())
        args.append(ctypes.c_uint(val) if isinstance(val, int) else val.encode())
    g_object_new.argtypes = [ctypes.c_size_t] + [S if isinstance(x, bytes) else U for x in args[1:]] + [P]
    return g_object_new(*(args + [None]))


d = desc(name='grayling', longname='Grayling', description='Suggestions as you type', language='other', license='AGPL-3.0-only',
         author='Grayling contributors', icon='grayling', layout='default', rank=0, hotkeys='', symbol='G', setup='/usr/bin/grayling-desktop --settings', layout_variant='',
         layout_option='', version='0.1.0', textdomain='grayling', icon_prop_key='grayling')
v, p = gvariant(d)
out.append(entry('engine_desc', '(v)', v, printed=p))
c = comp_new(b'org.freedesktop.IBus.Grayling', b'Grayling: suggestions as you type', b'0.1.0', b'AGPL-3.0-only', b'Grayling contributors',
             b'https://github.com/algoprog/grayling', b'/usr/lib/grayling/grayling-ibus --ibus', b'grayling')
comp_add(c, d)
v, p = gvariant(c)
out.append(entry('component', '(v)', v, printed=p))

os.makedirs(os.path.dirname(os.path.abspath(a.out)), exist_ok=True)
with open(a.out, 'w') as f:
    json.dump({"libibus": os.environ.get("LIBIBUS_VERSION", "unknown"), "entries": out}, f, indent=1, ensure_ascii=False)
    f.write('\n')
print('wrote', len(out), 'entries to', a.out)
