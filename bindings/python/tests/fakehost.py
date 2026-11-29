"""A fake engine host (docs/protocol.md) on the Unix socket of the data folder: what each op answers can be replaced, every frame is kept."""

import json
import os
import socket
import threading
import time
from pathlib import Path


class FakeHost:
    def __init__(self, socket_path, engine="0.1.0"):
        self.path = str(socket_path)
        self.engine = engine
        self.frames = []
        self.handlers = {}
        self.conns = []
        self._stop = False
        os.makedirs(os.path.dirname(self.path), mode=0o700, exist_ok=True)
        if os.path.exists(self.path):
            os.unlink(self.path)
        self.server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.server.bind(self.path)
        self.server.listen(8)
        threading.Thread(target=self._accept, daemon=True).start()

    def ops(self, op):
        return [f for f in self.frames if f.get("op") == op]

    def drop(self):
        for c in list(self.conns):
            try:
                c.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass
            c.close()

    def stop(self):
        self._stop = True
        self.drop()
        self.server.close()
        try:
            os.unlink(self.path)
        except OSError:
            pass

    def _accept(self):
        while not self._stop:
            try:
                c, _ = self.server.accept()
            except OSError:
                return
            self.conns.append(c)
            threading.Thread(target=self._serve, args=(c,), daemon=True).start()

    def _serve(self, c):
        lock = threading.Lock()
        buf = b""

        def send(obj):
            with lock:
                try:
                    c.sendall((json.dumps(obj) + "\n").encode())
                except OSError:
                    pass

        def handle(f):
            op = f.get("op")
            h = self.handlers.get(op)
            if op == "hello" and h is None:
                r = {"protocol": 1, "engine": self.engine, "pid": os.getpid()}
            elif h is not None:
                r = h(f)
            else:
                r = {"ok": True}
            if r == "ignore":
                return
            if isinstance(r, dict) and "error" in r:
                send({"id": f["id"], **r})
            else:
                send({"id": f["id"], **(r or {})})

        while True:
            try:
                d = c.recv(65536)
            except OSError:
                return
            if not d:
                return
            buf += d
            while b"\n" in buf:
                line, buf = buf.split(b"\n", 1)
                f = json.loads(line)
                self.frames.append(f)
                threading.Thread(target=handle, args=(f,), daemon=True).start()
