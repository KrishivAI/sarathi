#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""PB4 leak test, the check: reads every request body the stub kept and the brief set, and fails when a request
carries a brief's rules (serialized, by key name, or a rule value the brief text does not hold and the run's first
request did not already show), an Expectation rejection, or a `check` result other than `pass` or `fail: ` and a
site-rule rejection.

Usage: pb4_leak_check.py BRIEFS BODIES_DIR
"""
import glob
import json
import re
import sys

briefs = [json.loads(line) for line in open(sys.argv[1]) if line.strip()][1:]
bodies = [(p, open(p).read()) for p in sorted(glob.glob(sys.argv[2] + "/*.json"))]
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


def results(body, name_ids):
    for m in body.get("messages", []):
        for b in m.get("content", []) if isinstance(m.get("content"), list) else []:
            if b.get("type") == "tool_result" and b.get("tool_use_id") in name_ids:
                c = b.get("content")
                yield c if isinstance(c, str) else "".join(x.get("text", "") for x in c or [])


first_seen = {}
checks = 0
for path, raw in bodies:
    body = json.loads(raw)
    task = first_user_text(body)
    owner = [b for b in briefs if b["text"] in task]
    if len(owner) != 1:
        bad.append(f"{path}: belongs to {len(owner)} briefs")
        continue
    b = owner[0]
    start = first_seen.setdefault((b["id"], body.get("model"), "check" in raw), raw)
    for rule in b["expect"]:
        for form in (json.dumps(rule), json.dumps(rule, separators=(",", ":"))):
            if form in raw:
                bad.append(f"{path}: carries {b['id']}'s rule {form}")
        values = [v for k, v in rule.items() if k in ("equals", "one_of", "none_of", "token")]
        flat = []
        for v in values:
            flat.extend(v if isinstance(v, list) else [v])
        for v in flat:
            s = str(v)
            if len(s) >= 3 and s.lower() not in b["text"].lower() and s not in start and s in raw:
                bad.append(f"{path}: carries {b['id']}'s rule value {s!r}")
    for k in KEYS:
        if k in raw:
            bad.append(f"{path}: carries the key {k}")
    if "of the brief does not hold" in raw:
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
