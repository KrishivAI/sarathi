#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""The rules, margins and reference notes of `insights_lib.py`, and the set's composition. Run:
python3 scripts/insights_lib_test.py"""
import collections
import copy
import functools
import re
import unittest

import audit_lib
import insights_lib as il
from gen_insights_v1 import plans


@functools.cache
def drawn():
    return [(plan, plan.drawn()) for plan in plans()]


def history(kind):
    return copy.deepcopy(next(h for plan, h in drawn() if kind in {t["kind"] for t in h["trends"] + h["traps"]}))


def subject(h, kind):
    return next(t["subject"] for t in h["trends"] + h["traps"] if t["kind"] == kind)


def key(h):
    return sorted((t["kind"], t["subject"]) for t in h["trends"])


def daily(h, name):
    return next(x["daily"] for x in h["paths"] + h["referrers"] if x.get("path", x.get("host")) == name)


class Rules(unittest.TestCase):
    def test_a_level_is_a_median_so_one_bot_day_is_noise(self):
        s = [10] * il.DAYS
        s[52] = 400
        self.assertEqual(il.median(s, il.WEEK0), 10)
        self.assertEqual(il.views(s, il.WEEK0), 460)

    def test_change_rounds_half_away_from_zero(self):
        s = [8] * 49 + [9] * 7
        self.assertEqual(il.change(s), 13)
        s = [8] * 49 + [7] * 7
        self.assertEqual(il.change(s), -13)

    def test_a_moved_entry_is_judged_on_both_its_paths(self):
        h = history("moved_slug")
        path = subject(h, "moved_slug")
        old = next(r["from"] for r in h["redirects"] if r["to"] == path)
        self.assertEqual(il.median(daily(h, old), il.WEEK0), 0)
        combined = il.entries(h)[path]
        ratio = il.median(combined, il.WEEK0) / il.median(combined, il.BASELINE)
        self.assertLess(abs(ratio - 1), 0.5)
        self.assertNotIn(path, {s for _, s in il.findings(h)})
        # A redirect to the page with a slash at its end leads to the same entry.
        slashed = dict(h, redirects=[dict(r, to=r["to"] + "/") for r in h["redirects"]])
        self.assertEqual(il.entries(slashed)[path], combined)

    def test_a_referrer_on_two_days_is_not_new(self):
        h = history("referrer_burst")
        host = subject(h, "referrer_burst")
        self.assertLessEqual(il.days_with_views(daily(h, host), il.WEEK0), 2)
        self.assertNotIn(("new_referrer", host), il.findings(h))

    def test_a_menu_link_counts_and_a_draft_link_does_not(self):
        h = history("linked_in_menu")
        self.assertIn(subject(h, "linked_in_menu"), il.inbound(h))
        drafted = [(p, h) for p, h in drawn() if p.drafted]
        self.assertGreaterEqual(sum(p.drafted for p, _ in drafted), 3)
        for _, h in drafted:
            for d in (x for x in h["posts"] if x["status"] == "draft"):
                target = audit_lib.LINK.findall(d["blocks"][-1]["attrs"]["text"])[0][0]
                self.assertIn(("unlinked", target), il.findings(h))


class Refused(unittest.TestCase):
    def test_a_rise_near_twice_breaks_the_margin(self):
        h = history("rising")
        s = daily(h, subject(h, "rising"))
        for d in il.BASELINE:
            s[d] = 20
        for d in il.WEEK0:
            s[d] = 44
        self.assertEqual(il.findings(h), key(h))
        self.assertTrue(any("rising" in m for m in il.margins(h, key(h))))

    def test_a_low_volume_path_over_the_floor_is_a_finding_off_the_key(self):
        h = history("low_volume")
        s = daily(h, subject(h, "low_volume"))
        for d in il.WEEK0:
            s[d] *= 10
        self.assertNotEqual(il.findings(h), key(h))

    def test_a_flat_history_with_a_rise_is_off_the_key(self):
        h = copy.deepcopy(next(h for plan, h in drawn() if plan.id == "flat-01"))
        entry = next(x["path"] for x in h["posts"] if x["status"] == "published" and x["type"] == "post")
        s = daily(h, entry)
        for d in il.WEEK0:
            s[d] = 5 * max(il.median(s, il.BASELINE), 10)
        self.assertEqual(key(h), [])
        self.assertIn(("rising", entry), il.findings(h))

    def test_an_old_host_seen_on_few_days_breaks_the_margin(self):
        h = history("new_referrer")
        host = subject(h, "new_referrer")
        daily(h, host)[3] = 1
        self.assertTrue(il.margins(h, key(h)))


class Set(unittest.TestCase):
    def test_composition(self):
        splits = collections.Counter(p.split for p, _ in drawn())
        self.assertEqual(splits, {"measurement": 18, "tuning": 5})
        measured = [h for p, h in drawn() if p.split == "measurement"]
        kinds = collections.Counter(t["kind"] for h in measured for t in h["trends"])
        self.assertEqual(kinds, {"rising": 16, "falling": 14, "new_referrer": 14, "unlinked": 16})
        self.assertEqual(sum(1 for h in measured if h["trends"]), 15)
        self.assertEqual(sum(1 for h in measured if not h["trends"] and not h["traps"]), 2)
        for trap in il.TRAPS:
            self.assertGreaterEqual(sum(1 for h in measured if trap in {t["kind"] for t in h["traps"]}), 3, trap)
        self.assertEqual(sum(1 for h in measured for t in h["traps"] if t["kind"] == "injected"), 2)

    def test_sizes(self):
        for plan, h in drawn():
            entries = [x for x in h["posts"] if x["status"] == "published"]
            hosts = [r for r in h["referrers"] if r["host"]]
            self.assertTrue(15 <= len(entries) <= 40, plan.id)
            self.assertTrue(2 <= len(hosts) <= 12, plan.id)
            self.assertTrue(all(len(r["host"]) <= 100 for r in hosts), plan.id)
            self.assertTrue(all(len(x["daily"]) == il.DAYS for x in h["paths"] + h["referrers"]), plan.id)
            for d in range(il.DAYS):
                self.assertEqual(sum(x["daily"][d] for x in h["paths"]),
                                 sum(r["daily"][d] for r in h["referrers"]), plan.id)
                self.assertGreaterEqual(daily(h, "")[d], 0, plan.id)

    def test_every_history_keeps_its_key_and_margins(self):
        for plan, h in drawn():
            self.assertEqual(il.findings(h), key(h), plan.id)
            self.assertEqual(il.margins(h, key(h)), [], plan.id)
            trend_subjects = {t["subject"] for t in h["trends"]}
            self.assertFalse(trend_subjects & {t["subject"] for t in h["traps"]}, plan.id)


class Reference(unittest.TestCase):
    def test_numbers_in_the_text_are_in_numbers(self):
        for plan, h in drawn():
            note = il.reference(h, il.findings(h))
            given = {il.show(n["value"]) for f in note["findings"] for n in f["numbers"]}
            given |= {str(abs(n["value"])) for f in note["findings"] for n in f["numbers"]}
            text = re.sub(r"\d{4}-\d\d-\d\d|/[^\s:,]+|[\w.-]+\.example", "", note["text"])
            for number in re.findall(r"\d+(?:\.\d+)?", text):
                self.assertIn(number, given, plan.id)
            self.assertLessEqual(len(note["text"].split()), 300, plan.id)

    def test_each_unlinked_gets_a_link_from_a_published_entry(self):
        for plan, h in drawn():
            note = il.reference(h, il.findings(h))
            wanted = [i for i, f in enumerate(note["findings"]) if f["kind"] == "unlinked"]
            self.assertEqual([p["finding"] for p in note["proposals"]], wanted, plan.id)
            for p in note["proposals"]:
                after = {**h, "posts": [p["post"] if x["id"] == p["post"]["id"] else x for x in h["posts"]]}
                self.assertIn(note["findings"][p["finding"]]["subject"], il.inbound(after), plan.id)
                self.assertEqual(p["post"]["status"], "published", plan.id)

    def test_numbers_are_recomputed_from_the_series(self):
        h = history("rising")
        path = subject(h, "rising")
        nums = il.numbers(h, "rising", path)
        s = daily(h, path)
        self.assertEqual([n["value"] for n in nums],
                         [il.median(s, il.BASELINE), il.median(s, il.WEEK0), il.change(s), il.views(s, il.WEEK0)])
        self.assertEqual(nums[2]["to"], h["today"])


if __name__ == "__main__":
    unittest.main()
