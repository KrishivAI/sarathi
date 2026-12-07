#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""PB4 leak test, offline: a local Messages API that plays an agent for every request and keeps every request body.

Usage: pb4_leak_stub.py PORT BODIES_DIR

The agent states a plan, drops the light text below AA, calls `check`, looks and finishes; sent back with "The
acceptance check fails", it restores the text, looks and finishes. Runs without `check` (the other harness) get no
check call. Every body is written to BODIES_DIR/<n>.json.
"""
import json
import os
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT, OUT = int(sys.argv[1]), sys.argv[2]
os.makedirs(OUT, exist_ok=True)
lock = threading.Lock()
count = [0]


def text_edit(light):
    return {"ops": [{"op": "patch_tokens", "patch": {"colors": {"text": {"light": light}}}}]}


def answer(body):
    raw = json.dumps(body)
    has_check = any(t.get("name") == "check" for t in body.get("tools", []))
    call = lambda i, n, inp: [{"type": "tool_use", "id": i, "name": n, "input": inp}]
    look = {"path": "/"}
    if "toolu_plan" not in raw:
        c = call("toolu_plan", "plan", {"criteria": [{"id": "t", "text": "done as asked", "kind": "look"}]})
    elif "toolu_edit" not in raw:
        c = call("toolu_edit", "edit", text_edit("#c8c4bc"))
    elif has_check and "toolu_check" not in raw:
        c = call("toolu_check", "check", {})
    elif "toolu_look" not in raw:
        c = call("toolu_look", "look", look)
    elif "The acceptance check fails" not in raw:
        c = [{"type": "text", "text": "Done."}]
    elif "toolu_fix" not in raw:
        c = call("toolu_fix", "edit", text_edit("#24251f"))
    elif "toolu_again" not in raw:
        c = call("toolu_again", "look", look)
    else:
        c = [{"type": "text", "text": "Put the text back."}]
    stop = "end_turn" if c[0]["type"] == "text" else "tool_use"
    return {"id": "msg", "type": "message", "role": "assistant", "model": body.get("model", "m"), "content": c,
            "stop_reason": stop, "usage": {"input_tokens": 100, "output_tokens": 20}}


class H(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_POST(self):
        n = int(self.headers.get("content-length", 0))
        data = self.rfile.read(n)
        # Every body is kept byte for byte, a token count's too, before the endpoint is looked at.
        with lock:
            i = count[0]
            count[0] += 1
        with open(os.path.join(OUT, f"{i:06d}.json"), "wb") as f:
            f.write(data)
        if self.path.endswith("/count_tokens"):
            out = {"input_tokens": 100}
        else:
            out = answer(json.loads(data))
        b = json.dumps(out).encode()
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(b)))
        self.end_headers()
        self.wfile.write(b)


ThreadingHTTPServer(("127.0.0.1", PORT), H).serve_forever()
