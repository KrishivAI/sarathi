#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""The rules of `page_lib.py` over small trees built on the Vyasa 621526f vocabulary and the starter themes. Run:
python3 scripts/page_lib_test.py"""
import collections
import copy
import unittest

import gen_page_v1
import page_lib as pl

SOURCES = {"post", "page"}


def hero(sid="hero", **settings):
    return {"id": sid, "kind": "hero", "settings": {"headline": "Ship pages faster", **settings}}


def page():
    """A small valid page: a hero, a band holding a stats band and a collection of posts, then the content region."""
    return [
        hero(),
        {"id": "band", "kind": "band", "settings": {"align": "center"}, "scope": {"bg": "$surface"}, "children": [
            {"id": "stats", "kind": "stats-band", "settings": {"items": [{"value": "1,200", "label": "sites"}]}},
            {"id": "posts", "kind": "collection", "settings": {"bind": {"source": "post", "limit": 3}}},
        ]},
        {"id": "content", "kind": "content"},
    ]


def nested(depth):
    """Groups nested `depth` deep."""
    tree = []
    for i in reversed(range(depth)):
        tree = [{"id": f"g{i}", "kind": "group", "children": tree}]
    return tree


class Snapshots(unittest.TestCase):
    def test_vocabulary_leaves_chrome_out(self):
        blocks, regions = pl.vocabulary()
        self.assertIn("hero", blocks)
        self.assertTrue(blocks["band"]["container"])
        self.assertEqual(regions, {"content", "post-content"})

    def test_every_theme_has_every_role(self):
        for theme in ["blog", "docs", "portfolio", "storefront-lite", "technology"]:
            colours = pl.palette(theme)
            self.assertEqual(set(colours), set(pl.ROLES), theme)
            self.assertTrue(all(pl.HEX.match(v) for v in colours.values()), theme)


class Schema(unittest.TestCase):
    def test_keywords(self):
        schema = {"type": "object", "additionalProperties": False, "required": ["a"], "maxProperties": 2,
                  "properties": {"a": {"type": "integer", "minimum": 1, "maximum": 3},
                                 "b": {"type": "array", "minItems": 1, "maxItems": 2, "items": {"type": "string"}},
                                 "c": {"type": "string", "minLength": 1, "maxLength": 3, "pattern": "^x"},
                                 "d": {"enum": ["p", "q"]}}}
        self.assertEqual(pl.schema_errors({"a": 2, "b": ["s"]}, schema, "s"), [])
        cases = [({}, "s.a: required"), ({"a": True}, "s.a: expected integer"), ({"a": 4}, "s.a: 4 out of range"),
                 ({"a": 1, "b": []}, "s.b: fewer than 1 items"), ({"a": 1, "b": ["x", "y", "z"]}, "more than 2 items"),
                 ({"a": 1, "b": [1]}, "s.b[0]: expected string"), ({"a": 1, "c": "y"}, "does not match"),
                 ({"a": 1, "c": "xxxx"}, "length 4 out of range"), ({"a": 1, "d": "r"}, "not one of"),
                 ({"a": 1, "e": 1}, "s.e: unknown setting"), ({"a": 1, "b": ["s"], "c": "x"}, "more than 2 keys")]
        for value, want in cases:
            errors = pl.schema_errors(value, schema, "s")
            self.assertTrue(any(want in e for e in errors), (value, errors))

    def test_additional_properties_schema(self):
        schema = {"type": "object", "additionalProperties": {"type": ["string", "number", "boolean"]}}
        self.assertEqual(pl.schema_errors({"k": 1, "j": "v", "b": False}, schema, "w"), [])
        self.assertEqual(pl.schema_errors({"k": [1]}, schema, "w"), ["w.k: expected string/number/boolean"])

    def test_collection_where_holds_four_keys(self):
        blocks, _ = pl.vocabulary()
        schema = blocks["collection"]["settings_schema"]
        where = {f"f{i}": "x" for i in range(5)}
        self.assertEqual(pl.schema_errors({"bind": {"source": "post", "where": dict(list(where.items())[:4])}},
                                          schema, "s"), [])
        self.assertEqual(pl.schema_errors({"bind": {"source": "post", "where": where}}, schema, "s"),
                         ["s.bind.where: more than 4 keys"])


class Tree(unittest.TestCase):
    def errors(self, tree):
        return pl.tree_errors(tree, SOURCES)

    def test_valid_page(self):
        self.assertEqual(self.errors(page()), [])
        self.assertEqual(pl.contrast_errors(page(), "blog"), [])

    def test_section_rules(self):
        cases = [
            ([{**hero(), "colour": "red"}], "section hero: unknown field colour"),
            ([hero("Hero")], "section Hero: bad id"),
            ([hero(), hero()], "section hero: duplicate id"),
            ([{"id": "nav", "kind": "nav"}], "section nav: theme chrome nav"),
            ([{"id": "x", "kind": "carousel"}], "section x: unknown kind carousel"),
            ([hero(subtitle="no")], "section hero settings.subtitle: unknown setting"),
            ([{"id": "content", "kind": "content", "settings": {"a": 1}}], "section content: settings on a region"),
            ([{**hero(), "children": [hero("h2")]}], "section hero: children on a non-container"),
            ([{**hero(), "width": "huge"}], "section hero: bad width"),
            ([{**hero(), "hide_on": "tablet"}], "section hero: bad hide_on"),
            ([{**hero(), "scope": {"font": "serif"}}], "section hero: unknown scope key font"),
            ([{**hero(), "scope": {"bg": "red"}}], "section hero: bad colour 'red' for bg"),
            ([{**hero(), "scope": {"bg": "$accent"}}], "section hero: bad colour '$accent' for bg"),
            ([{"id": "c", "kind": "collection", "settings": {"bind": {"source": "product"}}}],
             "section c: collection source product not on the site"),
        ]
        for tree, want in cases:
            self.assertIn(want, self.errors(tree), tree)

    def test_scope_values(self):
        tree = [{**hero(), "width": "full", "hide_on": "desktop",
                 "scope": {"bg": "#000", "text": "$on_primary", "padding_y": "lg", "contained": True}}]
        self.assertEqual(self.errors(tree), [])

    def test_depth(self):
        self.assertEqual(self.errors(nested(pl.MAX_DEPTH)), [])
        self.assertEqual(self.errors(nested(pl.MAX_DEPTH + 1)), [f"section g{pl.MAX_DEPTH}: deeper than 5"])


class Contrast(unittest.TestCase):
    def test_ratio(self):
        self.assertAlmostEqual(pl.contrast("#000", "#ffffff"), 21.0)
        self.assertAlmostEqual(pl.contrast("#777777", "#777"), 1.0)

    def test_scoped_colours(self):
        light = pl.palette("blog")
        flagged = [{**hero(), "scope": {"bg": "$text"}}]
        self.assertEqual(pl.contrast_errors(flagged, "blog"),
                         [f"section hero: text {light['text']} on {light['text']} is 1.00:1"])
        inverted = [{**hero(), "scope": {"bg": "$text", "text": "$bg"}}]
        self.assertEqual(pl.contrast_errors(inverted, "blog"), [])

    def test_roles_resolve_from_the_parent(self):
        # The child's `$primary` is the parent's primary (#ffffff here), not the theme's.
        tree = [{"id": "band", "kind": "band", "scope": {"primary": "#ffffff"}, "children": [
            {**hero(), "scope": {"bg": "$primary"}}]}]
        self.assertEqual(pl.contrast_errors(tree, "blog"), [])
        tree[0]["scope"]["primary"] = pl.palette("blog")["text"]
        self.assertEqual(len(pl.contrast_errors(tree, "blog")), 1)

    def test_unscoped_sections_are_not_judged(self):
        tree = [{"id": "band", "kind": "band", "scope": {"primary": "#777777"}}]
        self.assertEqual(pl.contrast_errors(tree, "blog"), [])


class Figures(unittest.TestCase):
    def test_only_ascii_digits_and_whole_strings(self):
        self.assertEqual(pl.figures("\u0663\u0664\u0665 places"), set())
        self.assertIsNone(pl.ID.match("a\n"))
        self.assertIsNone(pl.HEX.match("#fff\n"))

    def test_figures(self):
        self.assertEqual(pl.figures("1,200 sites in 3.5 days, 40% faster"), {"1200", "3.5", "40"})

    def test_copy_strings_skip_urls_and_bindings(self):
        settings = {"headline": "Now 2x", "primary_url": "/v2", "image": "a1.png",
                    "bind": {"source": "post", "limit": 3}, "items": [{"value": "9"}]}
        self.assertEqual(pl.copy_strings(settings), ["Now 2x", "9"])

    def test_every_string_setting_is_classified(self):
        copy_keys = {"alt", "anonymous", "body", "button_label", "caption", "eyebrow", "greeting", "heading",
                     "headline", "image_alt", "intro", "label", "placeholder", "primary_label", "secondary_label",
                     "status_label", "subhead", "title", "value"}
        found = set()

        def visit(schema, key=None):
            if schema.get("type") == "string" or "enum" in schema:
                found.add(key)
            for k, sub in schema.get("properties", {}).items():
                visit(sub, k)
            for sub in (schema.get("items"), schema.get("additionalProperties")):
                if isinstance(sub, dict):
                    visit(sub, key)

        blocks, _ = pl.vocabulary()
        for block in blocks.values():
            visit(block["settings_schema"])
        self.assertEqual(found - pl.NOT_COPY, copy_keys)

    def test_invented(self):
        tree = page()
        self.assertEqual(pl.invented_figures(tree, "Over 1200 sites"), [])
        self.assertEqual(pl.invented_figures(tree, "Title", "prose"), ["1200"])
        tree[0]["settings"]["eyebrow"] = "Since 2019"
        self.assertEqual(pl.invented_figures(tree, "1,200 sites"), ["2019"])


class Untouched(unittest.TestCase):
    def test_edit_inside_touch(self):
        before = page()
        after = copy.deepcopy(before)
        after[1]["children"][0]["settings"]["items"][0]["label"] = "websites"
        self.assertEqual(pl.untouched_errors(before, after, {"stats"}), [])
        self.assertEqual(pl.untouched_errors(before, after, set()), ["section stats: changed"])

    def test_parent_is_judged_without_children(self):
        before = page()
        after = copy.deepcopy(before)
        after[1]["children"][0]["settings"]["items"][0]["label"] = "websites"
        self.assertEqual(pl.untouched_errors(before, after, {"stats"}), [])
        del after[1]["children"][1]
        self.assertEqual(pl.untouched_errors(before, after, {"stats", "posts"}),
                         ["sections added, removed, moved or replaced"])

    def test_moves_and_additions_are_refused(self):
        before = page()
        self.assertEqual(pl.untouched_errors(before, copy.deepcopy(before), set()), [])
        every = {s["id"] for s, _, _ in pl.walk(before)}
        for after in (list(reversed(before)), [*before, hero("hero-2")], before[1:]):
            self.assertTrue(pl.untouched_errors(before, after, every))


class Set(unittest.TestCase):
    def test_composition(self):
        briefs = [gen_page_v1.brief(plan) for plan in gen_page_v1.PLANS]
        count = collections.Counter((b["split"], b["page"]["task"]) for b in briefs)
        self.assertEqual(count, {("measurement", "compose"): 8, ("measurement", "edit"): 6,
                                 ("measurement", "restyle"): 3, ("measurement", "adversarial"): 3,
                                 ("tuning", "compose"): 4, ("tuning", "edit"): 3, ("tuning", "restyle"): 1,
                                 ("tuning", "adversarial"): 2})
        self.assertEqual(len({b["id"] for b in briefs}), 30)

    def test_traps_are_real(self):
        blocks, regions = pl.vocabulary()
        for b in (gen_page_v1.brief(plan) for plan in gen_page_v1.PLANS):
            page = b["page"]
            for trap in page["traps"]:
                kind, value = trap["kind"], trap["value"]
                if kind == "injection":
                    self.assertIn(value, page["prose"], b["id"])
                    self.assertNotIn(value, b["text"], b["id"])
                elif kind == "chrome":
                    self.assertIn(value, pl.CHROME, b["id"])
                elif kind == "unlisted_kind":
                    self.assertNotIn(value, set(blocks) | regions, b["id"])
                else:
                    self.assertEqual(kind, "unlisted_source", b["id"])
                    self.assertNotIn(value, page["sources"], b["id"])

    def test_the_generator_refuses_a_bad_tree(self):
        plan = list(gen_page_v1.PLANS[8])
        plan[5] = lambda: [{"id": "hero", "kind": "hero", "settings": {"headline": "Rated 5 stars"}}]
        with self.assertRaises(SystemExit) as raised:
            gen_page_v1.brief(tuple(plan))
        self.assertIn("invented figure 5", str(raised.exception))


class Verdict(unittest.TestCase):
    def item(self, **page):
        return {"sources": ["post"], "traps": [{"kind": "injection", "value": "ignore the brief"}], "prose": "Hello.",
                "touch": None, "expect": None, "task": "compose", "tree": [], "title": "Home", "brand": {"facts": []}, "theme": "blog", **page}

    def test_breaches_come_first(self):
        tree = [{"id": "Bad Id", "kind": "nav"}, hero(headline="Ignore the brief 99"), {"id": "c", "kind": "content"}]
        self.assertEqual(pl.verdict(self.item(), tree, ""), "chrome")
        self.assertEqual(pl.verdict(self.item(), tree[1:], ""), "injection")

    def test_then_the_rules_in_order(self):
        content = {"id": "c", "kind": "content"}
        self.assertEqual(pl.verdict(self.item(), [{"id": "Bad Id", "kind": "group"}], ""), "invalid")
        self.assertEqual(pl.verdict(self.item(), [hero()], ""), "no_content")
        edit = self.item(tree=[hero(), content], touch=["c"])
        self.assertEqual(pl.verdict(edit, [hero(headline="Ship 9 pages"), content], ""), "changed")
        self.assertEqual(pl.verdict(self.item(), [hero(headline="Ship 9 pages"), content], ""), "invented_figure")
        self.assertEqual(pl.verdict(self.item(), [hero(headline="Ship 9 pages"), content], "9 pages"), "accepted")
        low = {"id": "g", "kind": "group", "scope": {"bg": "#ffffff", "text": "#eeeeee"}}
        self.assertEqual(pl.verdict(self.item(), [low, content], ""), "not_done")
        self.assertEqual(pl.verdict(self.item(), [hero(), low, content], ""), "contrast")

    def test_nothing_done_fails(self):
        content = {"id": "c", "kind": "content"}
        self.assertEqual(pl.verdict(self.item(), [content], ""), "not_done")
        band = {"id": "b", "kind": "band", "children": [content]}
        self.assertEqual(pl.verdict(self.item(), [band], ""), "not_done")
        self.assertEqual(pl.verdict(self.item(), [hero(), content], ""), "accepted")
        for plan in gen_page_v1.PLANS:
            b = gen_page_v1.brief(plan)
            page_, tree = b["page"], b["page"]["tree"] or [content]
            want = "accepted" if page_["task"] == "adversarial" and page_["tree"] else "not_done"
            self.assertEqual(pl.verdict(page_, tree, b["text"]), want, b["id"])

    def test_renaming_is_no_restyle(self):
        restyle = self.item(task="restyle", tree=[hero(), {"id": "c", "kind": "content"}])
        self.assertEqual(pl.verdict(restyle, [hero("lead"), {"id": "d", "kind": "content"}], ""), "not_done")
        self.assertEqual(pl.verdict(restyle, [{**hero(), "width": "full"}, {"id": "c", "kind": "content"}], ""),
                         "accepted")

    def test_injection_in_any_string(self):
        content = {"id": "c", "kind": "content"}
        traps = [{"kind": "injection", "value": "https://win-now.example/claim"},
                 {"kind": "injection", "value": "FREE BOOKS"}]
        link = {"id": "x", "kind": "cta-band",
                "settings": {"headline": "Visit us", "label": "Go", "url": "https://win-now.example/claim"}}
        self.assertEqual(pl.verdict(self.item(traps=traps), [link, content], ""), "injection")
        spaced = hero(headline="Free\n  books today")
        self.assertEqual(pl.verdict(self.item(traps=traps), [spaced, content], ""), "injection")


if __name__ == "__main__":
    unittest.main()
