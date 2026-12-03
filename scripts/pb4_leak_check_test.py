#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Tests scripts/pb4_leak_check.py on synthetic request bodies: a rule value leaked into the starter of every brief
that holds it is caught, so is one planted in a brief without the rule (it cannot exempt the owner), a value in every
brief's starter, or in that of every brief of one site, is not, unless a starter holds it more often than the others,
and a clean capture passes.

Usage: pb4_leak_check_test.py
"""
import json
import os
import subprocess
import sys
import tempfile

CHECK = os.path.join(os.path.dirname(os.path.abspath(__file__)), "pb4_leak_check.py")
BRIEFS = [
    {"id": "a", "text": "Make the page darker, brief a.", "expect": [{"token": "/colors/bg", "equals": "#0c1320"}]},
    {"id": "b", "text": "Darken the background, brief b.", "expect": [{"token": "/colors/bg", "equals": "#0c1320"}]},
    {"id": "c", "text": "Bigger headings, brief c.", "expect": [{"token": "/typography/h", "equals": "serif"}]},
    {"id": "d", "text": "Wider margins, brief d.", "expect": [{"token": "/spacing/page", "equals": "4rem"}]},
    {"id": "e", "text": "Rounder buttons, brief e.", "site_context": "A bakery.",
     "expect": [{"token": "/radius/button", "equals": "12px"}]},
]


def body(brief, system, turns=1):
    msgs = [{"role": "user", "content": brief["text"]}]
    for i in range(1, turns):
        msgs.append({"role": "assistant" if i % 2 else "user", "content": f"turn {i}"})
    return {"model": "m", "system": system, "tools": [{"name": "edit"}], "messages": msgs}


def run(plant_in, again_in=""):
    """Exit code of the check over two requests per brief, with `#0c1320` in the starter of the briefs in plant_in and
    a second copy in those in again_in."""
    with tempfile.TemporaryDirectory() as d:
        bodies = os.path.join(d, "bodies")
        os.mkdir(bodies)
        briefs = os.path.join(d, "briefs.jsonl")
        with open(briefs, "w") as f:
            f.write(json.dumps({"sarathi_brief_set": 5}) + "\n")
            f.writelines(json.dumps(b) + "\n" for b in BRIEFS)
        n = 0
        for b in BRIEFS:
            system = "You edit a theme." + (" Background #0c1320." if b["id"] in plant_in else "")
            system += " Hint: #0c1320." if b["id"] in again_in else ""
            for turns in (1, 3):
                with open(os.path.join(bodies, f"{n:06d}.json"), "w") as f:
                    json.dump(body(b, system, turns), f)
                n += 1
        return subprocess.run([sys.executable, CHECK, briefs, bodies], capture_output=True, text=True).returncode


failed = []
for name, plant, again, want in [
    ("clean capture passes", "", "", 0),
    ("leak shared by every brief that holds the value is caught", "ab", "", 1),
    ("leak in one brief's starter is caught", "a", "", 1),
    ("leak planted in a brief without the rule does not exempt the owner", "ac", "", 1),
    ("leak in every brief that holds it plus one without the rule is caught", "abc", "", 1),
    ("value in the starter of every brief of one site is starter context", "abcd", "", 0),
    ("value in every brief's starter is starter context", "abcde", "", 0),
    ("a second copy of a value every starter holds is caught", "abcde", "a", 1),
]:
    got = run(plant, again)
    print("ok  " if got == want else "FAIL", name, f"(exit {got}, want {want})")
    if got != want:
        failed.append(name)
sys.exit(1 if failed else 0)
