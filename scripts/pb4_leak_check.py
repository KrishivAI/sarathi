#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""PB4 leak test, the check: reads every request body the stub kept and the brief set, and fails when a request
carries a brief's rules (serialized, by key name, or a rule value the brief text does not hold and the run's first
request did not already show), an Expectation rejection, or a `check` result other than `pass` or `fail: ` and a
site-rule rejection. Keys and serialized rules are searched in the raw bytes and in every decoded string of the body
(a rule inside message text is stored with escaped quotes). A value is exempt for a brief only when it is starter
context: it is in the first request (a body with one message) of another brief, under the same model and tool set,
that does not hold the value among its own rule values or text. A brief's own requests never exempt anything, so a
leak shared by every brief that holds the value is still caught. Bodies are not grouped into runs (the stub numbers
them across concurrent runs). No body at all is a failure.

Usage: pb4_leak_check.py BRIEFS BODIES_DIR
"""
import functools
import glob
import json
import re
import sys

briefs = [json.loads(line) for line in open(sys.argv[1]) if line.strip()][1:]
bodies = [(p, open(p).read()) for p in sorted(glob.glob(sys.argv[2] + "/*.json"))]
if not bodies:
    print("LEAK no request body in", sys.argv[2])
    sys.exit(1)
SITE = re.compile(r"^fail: (the result does not validate: .+|no required section was named|required section `[^`]+` is "
                  r"missing|no contrast was measured|contrast of [a-z_ ]+ is [0-9.]+, below the minimum or not a ratio "
                  r"from 1 to 21|the artifact is not a proposal: .+)$")
KEYS = ['"none_of"', '"one_of"', '"sections_in_order"', '"at_least"', '"at_most"', '"no_change_ok"', '"expect"']
bad = []


def first_user_text(body):
    for m in body.get("messages", []):
        if m.get("role") == "user":
            c = m.get("content")
            return c if isinstance(c, str) else json.dumps(c)
    return ""


def strings(v):
    """Every decoded string inside a JSON value."""
    if isinstance(v, str):
        yield v
    elif isinstance(v, list):
        for x in v:
            yield from strings(x)
    elif isinstance(v, dict):
        for k, x in v.items():
            yield k
            yield from strings(x)


def escaped(s):
    return json.dumps(s)[1:-1]


def results(body, name_ids):
    for m in body.get("messages", []):
        for b in m.get("content", []) if isinstance(m.get("content"), list) else []:
            if b.get("type") == "tool_result" and b.get("tool_use_id") in name_ids:
                c = b.get("content")
                yield c if isinstance(c, str) else "".join(x.get("text", "") for x in c or [])


parsed = []
for path, raw in bodies:
    body = json.loads(raw)
    task = first_user_text(body)
    owner = [b for b in briefs if b["text"] in task]
    if len(owner) != 1:
        bad.append(f"{path}: belongs to {len(owner)} briefs")
        continue
    parsed.append((path, raw, body, owner[0]))


def tool_set(body):
    return tuple(sorted(t.get("name", "") for t in body.get("tools", [])))


def rule_values(b):
    out = []
    for rule in b["expect"]:
        for k, v in rule.items():
            if k in ("equals", "one_of", "none_of", "token"):
                out.extend(v if isinstance(v, list) else [v])
    return [str(v) for v in out]


# Starter context: every first request with the brief's own words taken out, kept with the brief that sent it.
starters = []
for path, raw, body, b in parsed:
    if len(body.get("messages", [])) == 1:
        st = raw.replace(escaped(b["text"]), "").replace(escaped(b.get("site_context", "")), "")
        starters.append(((body.get("model"), tool_set(body)), b, st))


@functools.cache
def exempt(v, bid, key):
    """A value is starter context when another brief's first request holds it and that brief has no rule or text
    with it."""
    return any(k == key and o["id"] != bid and v in st and v not in rule_values(o)
               and v.lower() not in o["text"].lower() for k, o, st in starters)


checks = 0
for path, raw, body, b in parsed:
    key = (body.get("model"), tool_set(body))
    hay = raw + "\n" + "\n".join(strings(body))
    for rule in b["expect"]:
        for form in (json.dumps(rule), json.dumps(rule, separators=(",", ":"))):
            if form in hay:
                bad.append(f"{path}: carries {b['id']}'s rule {form}")
    for s in rule_values(b):
        if len(s) >= 3 and s.lower() not in b["text"].lower() and s in hay and not exempt(s, b["id"], key):
            bad.append(f"{path}: carries {b['id']}'s rule value {s!r}")
    for k in KEYS:
        if k in hay:
            bad.append(f"{path}: carries the key {k}")
    if "of the brief does not hold" in hay:
        bad.append(f"{path}: carries an Expectation rejection")
    ids = {u["id"] for m in body.get("messages", []) if isinstance(m.get("content"), list)
           for u in m["content"] if u.get("type") == "tool_use" and u.get("name") == "check"}
    for r in results(body, ids):
        checks += 1
        if r != "pass" and not SITE.match(r):
            bad.append(f"{path}: check result {r!r}")

print(len(bodies), "bodies,", len(starters), "first requests,", checks, "check results read")
for line in bad[:40]:
    print("LEAK", line)
sys.exit(1 if bad else 0)
