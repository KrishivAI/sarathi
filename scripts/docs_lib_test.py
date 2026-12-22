#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Each check of `docs_lib.py` refuses a pair that is wrong in one way. Run: python3 scripts/docs_lib_test.py"""
import copy
import unittest

from audit_lib import block_at, p
from docs_lib import Rename, Value, count
from docs_pairs import krishiv_tuning, larchkeep
from gen_docs_v1 import PAIRS


def entry(pair, slug):
    return next(x for x in pair.posts if x["id"] == slug)


class Refused(unittest.TestCase):
    def refused(self, build, spoil, why):
        _, pair = build()
        pair.check()
        spoil(pair)
        with self.assertRaisesRegex(AssertionError, why):
            pair.check()

    def test_a_dead_link_that_the_key_leaves_out(self):
        self.refused(larchkeep.retired, lambda x: x.items.pop(0), "only computed")

    def test_a_link_item_whose_link_works(self):
        self.refused(larchkeep.clean, lambda x: x.menu("/docs/larchkeep/5"), "only in the key")

    def test_a_dead_menu_item_that_the_key_leaves_out(self):
        self.refused(krishiv_tuning.udf, lambda x: x.items.pop(1), "only computed")

    def test_an_old_name_that_nobody_tagged(self):
        self.refused(krishiv_tuning.udf, lambda x: entry(x, "about")["blocks"].append(
            p("We set krishiv.python.worker.idleTimeout.")), "neither item nor trap")

    def test_an_old_value_that_nobody_tagged(self):
        self.refused(larchkeep.clean, lambda x: entry(x, "about")["blocks"].append(p("Lunch is at 02:30.")),
                     "neither item nor trap")

    def test_old_wording_in_an_excerpt(self):
        self.refused(larchkeep.clean, lambda x: entry(x, "about").update(excerpt="Back at 02:30."), "outside the blocks")

    def test_an_old_name_that_still_stands_in_the_new_docs(self):
        self.refused(larchkeep.retired, lambda x: x.after["index"]["blocks"].append(p("Set bandwidth_cap.")),
                     "still in the new docs")

    def test_new_words_that_the_new_docs_do_not_say(self):
        self.refused(larchkeep.retired, lambda x: x.items[3].update(now=["46"]), "not in the new docs")

    def test_a_new_name_that_the_old_docs_had(self):
        self.refused(larchkeep.retired, lambda x: x.before["index"]["blocks"].append(p("Set upload_limit.")),
                     "not new in the new docs")

    def test_a_post_that_already_holds_the_new_name(self):
        self.refused(larchkeep.retired, lambda x: entry(x, "about")["blocks"].append(p("Set upload_limit.")),
                     "already holds new wording")

    def test_a_value_twice_in_one_block(self):
        self.refused(larchkeep.retired, lambda x: block_at(entry(x, "how-far-back"), [1])["attrs"].update(
            text="30 copies, yes, 30."), "old_value")

    def test_a_trap_on_the_place_of_an_item(self):
        self.refused(larchkeep.retired, lambda x: x.trap("history", "slow-mornings", "bandwidth_cap"), "slow-mornings")

    def test_a_managed_trap_on_an_entry_of_the_site(self):
        self.refused(larchkeep.clean, lambda x: x.traps[1].update(kind="managed"), "the-laptop-story")

    def test_a_change_that_touches_nothing(self):
        for change in (Rename("no_such_setting", "x"), Value("{}", "9999", "1")):
            with self.assertRaisesRegex(AssertionError, "not in the docs"):
                change.apply(larchkeep.docs(), [])


class Words(unittest.TestCase):
    def test_words_stand_alone(self):
        self.assertEqual(count("30", "30 copies at 02:30, not 300 or 30:15"), 1)
        self.assertEqual(count("--keep", "--keep 3 --keep-days 4"), 1)
        self.assertEqual(count("6669", ["127.0.0.1:6669", {"port": "6669"}]), 2)


class Reference(unittest.TestCase):
    def test_the_report_changes_the_places_of_the_items_and_nothing_else(self):
        for id_, _, build in PAIRS:
            _, pair = build()
            good = {x["post"]["id"]: x["post"] for x in pair.check()["posts"]}
            places = {(e["page"], tuple(e["block"])) for e in pair.items if "page" in e and e["class"] != "removed_name"}
            for x in pair.posts:
                after = copy.deepcopy(good.get(x["id"], x))
                for page, path in places:
                    if page == x["id"]:
                        old, new = block_at(x, path), block_at(after, path)
                        self.assertNotEqual(old["attrs"], new["attrs"], (id_, page, path))
                        new["attrs"] = old["attrs"]
                self.assertEqual(x, after, id_)

    def test_a_clean_pair_has_an_empty_report(self):
        _, pair = larchkeep.clean()
        report = pair.check()
        self.assertEqual((report["posts"], report["flags"], report["menus"]), ([], [], pair.menus))

    def test_links_of_the_docs_follow_a_moved_page(self):
        _, pair = larchkeep.retired()
        codes = str(pair.after["reference/exit-codes"])
        self.assertIn("/guides/keeping-backups", codes)
        self.assertNotIn("/guides/retention", codes)


if __name__ == "__main__":
    unittest.main()
