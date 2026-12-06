#!/usr/bin/env python3
"""A stand-in for llama-server in the host's tests (Unix, python3). It takes llama-server's arguments, writes what it was started
with to `record-<pid>.json` next to itself, and acts as the file `mode` next to it says:

  healthy        answers /health with {"status": "ok"} at once
  loading:N      answers 503 "Loading model" for N seconds, then ok
  die:N          healthy, and after N seconds writes to stderr and exits with 7
  crash          writes to stderr and exits with 1 before it listens
  hang           listens, and never gets healthy
  ignore-term    healthy, and ignores SIGTERM
  no-lora        healthy, but exits with 1 before it listens when started with --lora (a build or file that cannot take the adapter)
"""
import http.server
import json
import os
import signal
import sys
import threading
import time

here = os.path.dirname(os.path.abspath(__file__))
mode = open(os.path.join(here, "mode")).read().strip()
args = sys.argv[1:]
port = int(args[args.index("--port") + 1])
with open(os.path.join(here, "record-%d.json" % os.getpid()), "w") as f:
    json.dump({"args": args, "env": dict(os.environ), "cwd": os.getcwd(), "pid": os.getpid(), "mode": mode}, f)

kind, _, value = mode.partition(":")
value = float(value) if value else 0.0
t0 = time.time()

if kind == "ignore-term":
    signal.signal(signal.SIGTERM, signal.SIG_IGN)
if kind == "crash" or (kind == "no-lora" and "--lora" in args):
    sys.stderr.write("llama: loading model\n")
    sys.stderr.write("llama: error: cannot load model: boom\n")
    sys.stderr.flush()
    sys.exit(1)


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_GET(self):
        ready = kind in ("healthy", "die", "ignore-term", "no-lora") or (kind == "loading" and time.time() - t0 >= value)
        if self.path != "/health":
            self.send_response(404)
            self.end_headers()
            return
        body = json.dumps({"status": "ok"} if ready else {"error": {"code": 503, "message": "Loading model"}}).encode()
        self.send_response(200 if ready else 503)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def die():
    sys.stderr.write("llama: segfault in decode\n")
    sys.stderr.flush()
    os._exit(7)


if kind == "die":
    threading.Timer(value, die).start()
http.server.ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
