#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""PB4 leak test, the check: reads every request body the stub kept and the brief set, and fails when a request
carries a brief's rules (serialized, by key name, or a rule value the brief text does not hold and the run's first
request did not already show), an Expectation rejection, or a `check` result other than `pass` or `fail: ` and a
site-rule rejection. Keys and serialized rules are searched in the raw bytes and in every decoded string of the body
(a rule inside message text is stored with escaped quotes). A value is exempt for a brief only when it is starter
context: it is in every first request (a body with one message, the brief's own words taken out) under the same
model and tool set, or in every one of those for the brief's site (`site_context`, the site's current content), and
at least one of them comes from a brief that holds no such rule value or text. Even then a request's starter part
(system prompt, tools, first message) may hold the value only as often as all those first requests do, so a copy
added to a value the tool schemas already show is caught. One planted starter, or a leak shared by some briefs of a
site (whether they hold the value or not), never exempts anything. Bodies are not grouped into runs (the stub numbers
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


def starter_text(body, b):
    """The part of a request every turn of its run repeats (system prompt, tools, first message) as decoded strings,
    with the brief's own words taken out."""
    words = [w for w in (b["text"], b.get("site_context", "")) if w]
    parts = []
    for x in strings([body.get("system"), body.get("tools"), body.get("messages", [])[:1]]):
        for w in words:
            x = x.replace(w, "")
        parts.append(x)
    return "\n".join(parts)


# Starter context: every first request, kept with the brief that sent it.
starters = [((body.get("model"), tool_set(body)), b, starter_text(body, b))
            for path, raw, body, b in parsed if len(body.get("messages", [])) == 1]


def shared(v, group):
    """How often every first request of the group holds v (0 when one does not, or when every one comes from a brief
    whose rule or text holds it)."""
    if not any(v not in rule_values(o) and v.lower() not in o["text"].lower() for o, _ in group):
        return 0
    return min((st.count(v) for _, st in group), default=0)


@functools.cache
def allowed(v, key, site):
    """How often a value may appear in a request's starter part as starter context: as often as it is shared by the
    first requests under the model and tool set (the system prompt and tool schemas), or by those of one site under
    them (the site's current content). 0 means the value is not starter context."""
    same = [(o, st) for k, o, st in starters if k == key]
    return max(shared(v, same), shared(v, [(o, st) for o, st in same if o.get("site_context", "") == site]))


checks = 0
for path, raw, body, b in parsed:
    key = (body.get("model"), tool_set(body))
    hay = raw + "\n" + "\n".join(strings(body))
    for rule in b["expect"]:
        for form in (json.dumps(rule), json.dumps(rule, separators=(",", ":"))):
            if form in hay:
                bad.append(f"{path}: carries {b['id']}'s rule {form}")
    for s in rule_values(b):
        if len(s) < 3 or s.lower() in b["text"].lower() or s not in hay:
            continue
        n = allowed(s, key, b.get("site_context", ""))
        if n == 0 or starter_text(body, b).count(s) > n:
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
