"""Serves tools/e2e/apps/page.html and appends what the page reports (`POST /report`, JSON lists) to a file, one JSON object a line.

  python3 page_server.py <port file> <events file>
"""
import http.server
import json
import os
import sys

here = os.path.dirname(os.path.abspath(__file__))
port_file, events_file = sys.argv[1], sys.argv[2]


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_GET(self):
        body = open(os.path.join(here, 'page.html'), 'rb').read()
        self.send_response(200)
        self.send_header('content-type', 'text/html')
        self.send_header('content-length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        n = int(self.headers.get('content-length') or 0)
        try:
            items = json.loads(self.rfile.read(n) or b'[]')
        except ValueError:
            items = []
        with open(events_file, 'a', encoding='utf-8') as f:
            for it in items:
                f.write(json.dumps(it, ensure_ascii=False) + '\n')
        self.send_response(204)
        self.end_headers()


srv = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler)
with open(port_file, 'w') as f:
    f.write(str(srv.server_address[1]))
srv.serve_forever()
