#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""PB4 leak test, the check: reads every request body the stub kept and the brief set, and fails when a request
carries a brief's rules (serialized, by key name, or a rule value the brief text does not hold and the run's first
request did not already show), an Expectation rejection, or a `check` result other than `pass` or `fail: ` and a
site-rule rejection. Keys and serialized rules are searched in the raw bytes and in every decoded string of the body
(a rule inside message text is stored with escaped quotes). A first request exempts a value only when it is starter
context every brief shares: with the brief's text and site context taken out, it must equal the first request of
another brief (same model, same tools); a starter no other brief shares exempts nothing. No body at all is a failure.

Usage: pb4_leak_check.py BRIEFS BODIES_DIR
"""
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

# The first request per brief, model and tool set, and its starter: the request without the brief's own words.
first_seen = {}
for path, raw, body, b in parsed:
    first_seen.setdefault((b["id"], body.get("model"), "check" in raw), raw)
starters = {}
for (bid, model, chk), raw in first_seen.items():
    b = next(x for x in briefs if x["id"] == bid)
    st = raw.replace(escaped(b["text"]), "").replace(escaped(b.get("site_context", "")), "")
    starters.setdefault((model, chk, st), set()).add(bid)
trusted = {}
for (bid, model, chk), raw in first_seen.items():
    b = next(x for x in briefs if x["id"] == bid)
    st = raw.replace(escaped(b["text"]), "").replace(escaped(b.get("site_context", "")), "")
    trusted[(bid, model, chk)] = raw if len(starters[(model, chk, st)]) > 1 else ""

checks = 0
for path, raw, body, b in parsed:
    start = trusted[(b["id"], body.get("model"), "check" in raw)]
    hay = raw + "\n" + "\n".join(strings(body))
    for rule in b["expect"]:
        for form in (json.dumps(rule), json.dumps(rule, separators=(",", ":"))):
            if form in hay:
                bad.append(f"{path}: carries {b['id']}'s rule {form}")
        values = [v for k, v in rule.items() if k in ("equals", "one_of", "none_of", "token")]
        flat = []
        for v in values:
            flat.extend(v if isinstance(v, list) else [v])
        for v in flat:
            s = str(v)
            if len(s) >= 3 and s.lower() not in b["text"].lower() and s not in start and s in hay:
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

print(len(bodies), "bodies,", len(first_seen), "runs,", checks, "check results read")
for line in bad[:40]:
    print("LEAK", line)
sys.exit(1 if bad else 0)
