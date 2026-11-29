"""Types keys into a GNOME Shell session through Mutter's RemoteDesktop D-Bus interface (real key events, as from a keyboard).

The RemoteDesktop session must live as long as the test (when it ends the Shell moves the focus), so one server holds it and the commands come through a socket:

  python3 gnome_keys.py --serve /path/to/socket &
  python3 gnome_keys.py --to /path/to/socket "Hello" TAB ESC BS RET LEFT RIGHT CTRL+a DELAY=70 SLEEP=1.5 "more"
"""
import json
import os
import socket
import sys
import time

SYM = {'TAB': 0xff09, 'ESC': 0xff1b, 'BS': 0xff08, 'RET': 0xff0d, 'RETURN': 0xff0d, 'LEFT': 0xff51, 'RIGHT': 0xff53, 'END': 0xff57, 'HOME': 0xff50, 'DEL': 0xffff}


def serve(path):
    import gi

    gi.require_version('Gio', '2.0')
    from gi.repository import Gio, GLib

    bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
    iface = 'org.gnome.Mutter.RemoteDesktop.Session'

    def call(obj, i, method, args=None, sig=None):
        return bus.call_sync('org.gnome.Mutter.RemoteDesktop', obj, i, method, GLib.Variant(sig, args) if sig else None, None, Gio.DBusCallFlags.NONE, 5000, None)

    session = call('/org/gnome/Mutter/RemoteDesktop', 'org.gnome.Mutter.RemoteDesktop', 'CreateSession').unpack()[0]
    call(session, iface, 'Start')

    def press(ks, down):
        call(session, iface, 'NotifyKeyboardKeysym', (ks, down), '(ub)')

    def key(ks, delay):
        press(ks, True)
        press(ks, False)
        time.sleep(delay)

    def run(parts):
        delay = 0.13
        for part in parts:
            if part.startswith('DELAY='):
                delay = float(part[6:]) / 1000
            elif part.startswith('SLEEP='):
                time.sleep(float(part[6:]))
            elif part in SYM:
                key(SYM[part], delay)
            elif part.startswith('CTRL+'):
                press(0xffe3, True)
                key(SYM.get(part[5:], ord(part[5:]) if len(part[5:]) == 1 else 0), 0.05)
                press(0xffe3, False)
                time.sleep(delay)
            else:
                for ch in part:
                    key(ord(ch) if ord(ch) < 0x100 else 0x1000000 + ord(ch), delay)

    if os.path.exists(path):
        os.unlink(path)
    srv = socket.socket(socket.AF_UNIX)
    srv.bind(path)
    srv.listen(1)
    while True:
        c, _ = srv.accept()
        data = b''
        while not data.endswith(b'\n'):
            chunk = c.recv(65536)
            if not chunk:
                break
            data += chunk
        try:
            run(json.loads(data))
            c.sendall(b'ok\n')
        except Exception as e:  # noqa: BLE001
            c.sendall(f'error {e}\n'.encode())
        c.close()


if sys.argv[1] == '--serve':
    serve(sys.argv[2])
elif sys.argv[1] == '--to':
    c = socket.socket(socket.AF_UNIX)
    c.connect(sys.argv[2])
    c.sendall(json.dumps(sys.argv[3:]).encode() + b'\n')
    reply = c.makefile().readline().strip()
    if reply != 'ok':
        print(reply, file=sys.stderr)
        sys.exit(1)
