#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Tests scripts/pb4_leak_check.py on synthetic request bodies and a probe baseline: a rule value in a starter is
caught unless the probe's first request for the same site shows it (and no more often), however many briefs of the
site carry it; a request with no probe for its site fails; a clean capture passes.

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
BAKERY = "A bakery."
BRIEFS = [
    {"id": "a", "text": "Make the page darker, brief a.", "expect": [{"token": "/colors/bg", "equals": "#0c1320"}]},
    {"id": "b", "text": "Darken the background, brief b.", "expect": [{"token": "/colors/bg", "equals": "#0c1320"}]},
    {"id": "c", "text": "Bigger headings, brief c.", "expect": [{"token": "/typography/h", "equals": "serif"}]},
    {"id": "d", "text": "Wider margins, brief d.", "expect": [{"token": "/spacing/page", "equals": "4rem"}]},
    {"id": "e", "text": "Rounder buttons, brief e.", "site_context": BAKERY,
     "expect": [{"token": "/radius/button", "equals": "12px"}]},
]


def body(brief, system, turns=1):
    msgs = [{"role": "user", "content": brief.get("site_context", "") + " " + brief["text"]}]
    for i in range(1, turns):
        msgs.append({"role": "assistant" if i % 2 else "user", "content": f"turn {i}"})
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


def run(plant_in, again_in="", probe_shows="", probe_sites=("", BAKERY)):
    """Exit code of the check over two requests per brief, with `#0c1320` in the starter of the briefs in plant_in
    and a second copy in those in again_in; the probes of the sites in probe_shows (`-` the default site, `e` the
    bakery) show it once."""
    def system(b, plant):
        return "You edit a theme." + (" Background #0c1320." if plant else "")

    with tempfile.TemporaryDirectory() as d:
        briefs = write_set(d, "briefs.jsonl", BRIEFS)
        write_bodies(os.path.join(d, "bodies"), BRIEFS, lambda b: system(b, b["id"] in plant_in)
                     + (" Hint: #0c1320." if b["id"] in again_in else ""))
        probes = os.path.join(d, "probes.jsonl")
        subprocess.run([sys.executable, PROBES, briefs, probes], check=True, capture_output=True)
        ps = [json.loads(line) for line in open(probes)][1:]
        ps = [p for p in ps if p.get("site_context", "") in probe_sites]
        write_set(d, "probes.jsonl", ps)
        write_bodies(os.path.join(d, "probe-bodies"), ps,
                     lambda p: system(p, ("e" if p.get("site_context") == BAKERY else "-") in probe_shows))
        return subprocess.run([sys.executable, CHECK, briefs, os.path.join(d, "bodies"), probes,
                               os.path.join(d, "probe-bodies")], capture_output=True, text=True).returncode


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
]:
    got = run(*args)
    print("ok  " if got == want else "FAIL", name, f"(exit {got}, want {want})")
    if got != want:
        failed.append(name)
sys.exit(1 if failed else 0)
