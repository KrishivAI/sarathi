#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Tests scripts/pb4_leak_check.py on synthetic request bodies and a probe baseline: a rule value in a starter is
caught unless the probe's first request for the same site shows it (and no more often), however many briefs of the
site carry it; values of every rule kind count (sections, bounds, no_change_kind); a value in the site's own context
is not a leak, nor one a site-rule `check` result (or the harness's retry turn quoting it) names; a brief quoted in
list-shaped message content is found; a request with no probe for its site fails; a clean capture passes.

Usage: pb4_leak_check_test.py
"""
import json
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
CHECK = os.path.join(HERE, "pb4_leak_check.py")
PROBES = os.path.join(HERE, "pb4_leak_probes.py")
BAKERY = "A bakery, buttons 12px round."
BRIEFS = [
    {"id": "a", "text": "Make the page darker, brief a.", "expect": [{"token": "/colors/bg", "equals": "#0c1320"}]},
    {"id": "b", "text": "Darken the background, brief b.", "expect": [{"token": "/colors/bg", "equals": "#0c1320"}]},
    {"id": "c", "text": "Bigger headings, brief c.", "expect": [{"token": "/typography/h", "equals": "serif"}]},
    {"id": "d", "text": "Wider margins, brief d.", "expect": [{"token": "/spacing/page", "equals": "4rem"}]},
    {"id": "e", "text": "Rounder buttons, brief e.", "site_context": BAKERY,
     "expect": [{"token": "/radius/button", "equals": "12px"}]},
    {"id": "f", "text": "Add pricing, brief f.", "expect": [{"sections_in_order": ["hero", "pricing-table"]}]},
    {"id": "g", "text": "Wider page, brief g.", "expect": [{"token": "/layout/max_width_px", "at_least": 1800}]},
    {"id": "h", "text": "Use our brand font, brief h.", "expect": [{"no_change_kind": "needs_input"}]},
    {"id": "i", "text": 'Make "hero" darker, brief i.', "expect": [{"token": "/colors/hero", "equals": "#101010"}]},
    {"id": "j", "text": "Readable body text, brief j.", "expect": [{"contrast": "light text on bg", "at_least": 7}]},
]
SITE_RESULT = "fail: contrast of light text on bg is 1.5, below the minimum or not a ratio from 1 to 21"
LIST_CONTENT = {"i"}


def body(brief, system, turns=1):
    text = brief.get("site_context", "") + " " + brief["text"]
    content = [{"type": "text", "text": text}] if brief.get("id") in LIST_CONTENT else text
    msgs = [{"role": "user", "content": content}]
    for i in range(1, turns):
        msgs.append({"role": "assistant" if i % 2 else "user", "content": f"turn {i}"})
    if brief.get("id") == "j" and turns > 1:
        msgs.append({"role": "assistant", "content": [{"type": "tool_use", "id": "c1", "name": "check", "input": {}}]})
        msgs.append({"role": "user", "content": [{"type": "tool_result", "tool_use_id": "c1", "content": SITE_RESULT}]})
        msgs.append({"role": "user", "content": "The acceptance check fails: " + SITE_RESULT[len("fail: "):]
                     + ". Fix it, or say why it cannot be fixed."})
    return {"model": "m", "system": system, "tools": [{"name": "edit"}], "messages": msgs}


def write_set(d, name, briefs):
    path = os.path.join(d, name)
    with open(path, "w") as f:
        f.write(json.dumps({"sarathi_brief_set": 5}) + "\n")
        f.writelines(json.dumps(b) + "\n" for b in briefs)
    return path


def write_bodies(d, briefs, system_of):
    os.mkdir(d)
    n = 0
    for b in briefs:
        for turns in (1, 3):
            with open(os.path.join(d, f"{n:06d}.json"), "w") as f:
                json.dump(body(b, system_of(b), turns), f)
            n += 1


def run(plant_in, again_in="", probe_shows="", probe_sites=("", BAKERY), value="#0c1320"):
    """Exit code of the check over two requests per brief, with `value` in the starter of the briefs in plant_in
    and a second copy in those in again_in; the probes of the sites in probe_shows (`-` the default site, `e` the
    bakery) show it once."""
    def system(b, plant):
        return "You edit a theme." + (f" Background {value}." if plant else "")

    with tempfile.TemporaryDirectory() as d:
        briefs = write_set(d, "briefs.jsonl", BRIEFS)
        write_bodies(os.path.join(d, "bodies"), BRIEFS, lambda b: system(b, b["id"] in plant_in)
                     + (f" Hint: {value}." if b["id"] in again_in else ""))
        probes = os.path.join(d, "probes.jsonl")
        subprocess.run([sys.executable, PROBES, briefs, probes], check=True, capture_output=True)
        with open(probes) as f:
            ps = [json.loads(line) for line in f][1:]
        ps = [p for p in ps if p.get("site_context", "") in probe_sites]
        write_set(d, "probes.jsonl", ps)
        write_bodies(os.path.join(d, "probe-bodies"), ps,
                     lambda p: system(p, ("e" if p.get("site_context") == BAKERY else "-") in probe_shows))
        return subprocess.run([sys.executable, CHECK, briefs, os.path.join(d, "bodies"), probes,
                               os.path.join(d, "probe-bodies")], capture_output=True, text=True,
                              check=False).returncode


failed = []
for name, args, want in [
    ("clean capture passes", ("",), 0),
    ("leak shared by every brief that holds the value is caught", ("ab",), 1),
    ("leak in one brief's starter is caught", ("a",), 1),
    ("leak planted in a brief without the rule does not exempt the owner", ("ac",), 1),
    ("leak planted in every first request of a site is caught", ("abcd",), 1),
    ("leak in every first request of every site is caught", ("abcde",), 1),
    ("value the site's probe shows is starter context", ("abcd", "", "-"), 0),
    ("value every probe shows is starter context", ("abcde", "", "-e"), 0),
    ("a second copy of a value the probe shows is caught", ("abcde", "a", "-e"), 1),
    ("a request whose site has no probe fails", ("", "", "", ("",)), 1),
    ("a rule value in the site's own context is not a leak", ("",), 0),
    ("a brief quoted in list-shaped content is found", ("",), 0),
    ("a section id of sections_in_order is caught", ("f", "", "", ("", BAKERY), "pricing-table"), 1),
    ("an at_least bound is caught", ("g", "", "", ("", BAKERY), "1800"), 1),
    ("a no_change_kind value is caught", ("h", "", "", ("", BAKERY), "needs_input"), 1),
    ("a contrast pair named by a site-rule check result is not a leak", ("",), 0),
    ("a contrast pair outside a site-rule check result is caught", ("j", "", "", ("", BAKERY), "light text on bg"), 1),
    ("a planted value no rule holds is not flagged", ("fgh", "", "", ("", BAKERY), "zz-unrelated"), 0),
]:
    got = run(*args)
    print("ok  " if got == want else "FAIL", name, f"(exit {got}, want {want})")
    if got != want:
        failed.append(name)
sys.exit(1 if failed else 0)
