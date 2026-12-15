#!/usr/bin/env python3
"""A stand-in for overlordd's API in scripts/ci/linux-isolation.sh, so `overlord guard check` runs as a session user
with its remote calls answered: `POST /api/verb` (`guard facts`: the workspace's main session, the repositories
overlordd knows, the protected branches) and `POST /api/vault/scan` (no hit). Every request is logged to stderr.

  fake_overlordd.py PORT REPO
"""

import json
import sys
from http.server import BaseHTTPRequestHandler, HTTPServer

PORT, REPO = int(sys.argv[1]), sys.argv[2]
FACTS = {
    "main": "Main",
    "row_owner": None,
    "protected_push": False,
    "renumber_push": False,
    "repos": [REPO],
    "protected_branches": ["main"],
}


class Handler(BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("content-length", "0") or 0))
        print(f"fake overlordd: {self.path} {body.decode(errors='replace')}", file=sys.stderr, flush=True)
        if self.path == "/api/verb":
            answer = {"code": 0, "stdout": json.dumps(FACTS), "stderr": ""}
        elif self.path == "/api/vault/scan":
            answer = {"scanned": "change", "hits": []}
        else:
            self.send_response(404)
            self.end_headers()
            return
        data = json.dumps(answer).encode()
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *_):
        pass


HTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
