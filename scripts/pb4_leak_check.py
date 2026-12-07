#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""PB4 leak test, the check: reads every request body the stub kept and the brief set, and fails when a request
carries a brief's rules (serialized; by the key name of any rule kind in KEYS, which leaves out `token`, `equals` and
`contrast`, plain words in tool schemas and check results; or a value of any rule kind, booleans aside, of 3 or more
characters, that the brief text does not hold and the starter baseline does not show), an Expectation rejection, or
a `check` result other than `pass` or a site-rule rejection. Keys and serialized rules are searched in the raw bytes
and in every decoded string of the body (a rule inside message text is stored with escaped quotes); values likewise,
except in a site-rule `check` result and the harness's retry turn quoting it (the validator's own words, such as the
contrast pair it measured).

The starter baseline is independent of the run: the first requests of a probe run (`pb4_leak_probes.py`: one brief
per site with no rule at all, run through the same stub and harness), so no rule value can reach it by a leak. A rule
value is starter context only as often as the probe's first request for the same model, tool set and site shows it
(the system prompt, tool schemas and the site's current content); the starter part of a request (system prompt,
tools, first message, the brief's own words taken out) may hold it no more often, and a value the baseline does not
show may appear nowhere. A request whose model, tool set and site has no probe is a failure, and so is no body at all.
Bodies are not grouped into runs (the stub numbers them across concurrent runs).

Usage: pb4_leak_check.py BRIEFS BODIES_DIR PROBES PROBE_BODIES_DIR
"""
import functools
import glob
import json
import re
import sys

SITE = re.compile(r"^fail: (the result does not validate: .+|no required section was named|required section `[^`]+` is "
                  r"missing|no contrast was measured|contrast of [a-z_ ]+ is [0-9.]+, below the minimum or not a ratio "
                  r"from 1 to 21|the artifact is not a proposal: .+)$")
# The harness's one retry turn after a finish its surface check refuses (Vyasa `harness::sarathi::retry_message`).
RETRY = re.compile(r"^The acceptance check fails: (.+)\. Fix it, or say why it cannot be fixed\.$", re.DOTALL)
KEYS = ['"none_of"', '"one_of"', '"sections_in_order"', '"sections_exactly"', '"at_least"', '"at_most"', '"ignoring"',
        '"adjacent"', '"no_change_kind"', '"no_change_ok"', '"expect"']
bad = []


def load(briefs_path, bodies_dir):
    """The briefs of a set and every body of a capture with the one brief whose text its first message holds."""
    with open(briefs_path) as f:
        briefs = [json.loads(line) for line in f if line.strip()][1:]
    bodies = []
    for p in sorted(glob.glob(bodies_dir + "/*.json")):
        with open(p) as f:
            bodies.append((p, f.read()))
    if not bodies:
        bad.append(f"no request body in {bodies_dir}")
    parsed = []
    for path, raw in bodies:
        body = json.loads(raw)
        task = first_user_text(body)
        owner = [b for b in briefs if b["text"] in task]
        if len(owner) != 1:
            bad.append(f"{path}: belongs to {len(owner)} briefs")
            continue
        parsed.append((path, raw, body, owner[0]))
    return briefs, parsed


def first_user_text(body):
    for m in body.get("messages", []):
        if m.get("role") == "user":
            c = m.get("content")
            return c if isinstance(c, str) else "\n".join(strings(c))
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


def results(body, name_ids):
    for m in body.get("messages", []):
        for b in m.get("content", []) if isinstance(m.get("content"), list) else []:
            if b.get("type") == "tool_result" and b.get("tool_use_id") in name_ids:
                c = b.get("content")
                yield c if isinstance(c, str) else "".join(x.get("text", "") for x in c or [])


def value_hay(body):
    """The text searched for rule values: the body with every `check` result in a site-rule form (`SITE`, the
    validator's own words, such as the contrast pair it measured) and the harness's retry turn quoting one blanked,
    as JSON and as decoded strings."""
    ids = check_ids(body)
    msgs = []
    for m in body.get("messages", []):
        c = m.get("content")
        if isinstance(c, str) and m.get("role") == "user":
            r = RETRY.match(c)
            c = "" if r and SITE.match("fail: " + r.group(1)) else c
        if isinstance(c, list):
            c = [dict(x, content="") if x.get("type") == "tool_result" and x.get("tool_use_id") in ids
                 and SITE.match(next(results({"messages": [{"content": [x]}]}, ids), "")) else x for x in c]
        msgs.append(dict(m, content=c))
    rest = dict(body, messages=msgs)
    return json.dumps(rest, ensure_ascii=False) + "\n" + "\n".join(strings(rest))


def check_ids(body):
    return {u["id"] for m in body.get("messages", []) if isinstance(m.get("content"), list)
            for u in m["content"] if u.get("type") == "tool_use" and u.get("name") == "check"}


def group(body, b):
    return (body.get("model"), tuple(sorted(t.get("name", "") for t in body.get("tools", []))),
            b.get("site_context", ""))


def rule_values(b):
    """Every value of every rule kind (a list's items one by one), as text; booleans (`adjacent`) say nothing."""
    out = []
    for rule in b["expect"]:
        for v in rule.values():
            out.extend(x for x in (v if isinstance(v, list) else [v]) if not isinstance(x, bool))
    return [str(v) for v in out]


def starter_text(body, b):
    """The part of a request every turn of its run repeats (system prompt, tools, first message) as decoded strings,
    with the brief's own request taken out. The site context stays: the probe for the same site holds the same
    words, so a value the site itself shows counts on both sides."""
    return "\n".join(x.replace(b["text"], "")
                     for x in strings([body.get("system"), body.get("tools"), body.get("messages", [])[:1]]))


briefs, parsed = load(sys.argv[1], sys.argv[2])
probes, probe_parsed = load(sys.argv[3], sys.argv[4])
for p in probes:
    if p["expect"] or p.get("no_change_ok"):
        bad.append(f"probe {p['id']} holds rules; a baseline must hold none")
baseline = {}
for path, raw, body, p in probe_parsed:
    if len(body.get("messages", [])) == 1:
        baseline.setdefault(group(body, p), []).append(starter_text(body, p))


@functools.cache
def allowed(v, g):
    """How often the baseline's first requests for the group all show the value (0: not starter context)."""
    return min(st.count(v) for st in baseline[g])


checks = 0
for path, raw, body, b in parsed:
    g = group(body, b)
    if g not in baseline:
        bad.append(f"{path}: no probe for model {g[0]}, {len(g[1])} tools and {b['id']}'s site")
        continue
    hay = raw + "\n" + "\n".join(strings(body))
    for rule in b["expect"]:
        for form in (json.dumps(rule), json.dumps(rule, separators=(",", ":"))):
            if form in hay:
                bad.append(f"{path}: carries {b['id']}'s rule {form}")
    vals = value_hay(body)
    for s in rule_values(b):
        if len(s) < 3 or s.lower() in b["text"].lower() or s not in vals:
            continue
        n = allowed(s, g)
        if n == 0 or starter_text(body, b).count(s) > n:
            bad.append(f"{path}: carries {b['id']}'s rule value {s!r}")
    for k in KEYS:
        if k in hay:
            bad.append(f"{path}: carries the key {k}")
    if "of the brief does not hold" in hay:
        bad.append(f"{path}: carries an Expectation rejection")
    for r in results(body, check_ids(body)):
        checks += 1
        if r != "pass" and not SITE.match(r):
            bad.append(f"{path}: check result {r!r}")

print(len(parsed), "bodies,", sum(len(v) for v in baseline.values()), "probe first requests in", len(baseline),
      "groups,", checks, "check results read")
for line in bad[:40]:
    print("LEAK", line)
sys.exit(1 if bad else 0)
