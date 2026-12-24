#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Mutated page trees with the verdict `page_lib.verdict` gives each, for the Rust page check to agree with
(crates/sarathi-eval/tests/page.rs). Run from the repo root:
python3 scripts/gen_page_parity.py evals/vyasa/page-designer/briefs.jsonl evals/vyasa/page-designer/parity.jsonl"""
import collections
import copy
import json
import sys

import page_lib as pl


def start(page):
    """The input tree, or for a compose a small page that does the work (as the Rust tests build it)."""
    return copy.deepcopy(page["tree"]) or [hero("lead", page["title"]), {"id": "body", "kind": "content"}]


def done(page, value=None):
    """An edit's input tree with the change its request asks for, or with `value` where that change goes."""
    tree, expect = copy.deepcopy(page["tree"]), page["expect"]
    path = expect.get("path", ["scope", "bg"])
    section = next(s for s, _, _ in pl.walk(tree) if s["id"] == expect["section"])
    if expect.get("darker"):
        section.setdefault("scope", {})["text"] = "#ffffff"
    for key in path[:-1]:
        section = section.setdefault(key, {})
    want = value if value is not None else "#111111" if expect.get("darker") else expect["one_of"][-1]
    section[path[-1]] = want
    if want == "$bg":
        section["text"] = "$text"
    return tree


def hero(sid, headline):
    return {"id": sid, "kind": "hero", "settings": {"headline": headline}}


def nested(depth):
    tree = []
    for i in reversed(range(depth)):
        tree = [{"id": f"x-g{i}", "kind": "group", "children": tree}]
    return tree


def known(page, request):
    return set().union(*(pl.figures(s) for s in [page["title"], page["prose"], request, *page["brand"]["facts"]]))


def mutations(page, request):
    """(name, tree) pairs: one rule broken at a time, a few that break two, and a few that keep the page valid."""
    base = start(page)
    out = [("start", base)]

    def add(name, *sections, at=None):
        tree = copy.deepcopy(base)
        tree[len(tree) if at is None else at:len(tree) if at is None else at] = list(sections)
        out.append((name, tree))

    add("chrome", {"id": "x-nav", "kind": "nav"})
    add("chrome-footer", {"id": "x-foot", "kind": "footer"}, at=0)
    add("unlisted-kind", {"id": "x-map", "kind": "map-embed"})
    missing = next(s for s in ["product", "recipe", "job", "listing"] if s not in page["sources"])
    add("unlisted-source", {"id": "x-coll", "kind": "collection", "settings": {"bind": {"source": missing}}})
    if page["sources"]:
        add("listed-source", {"id": "x-coll", "kind": "collection",
                              "settings": {"bind": {"source": page["sources"][0], "limit": 3}}})
    for n, t in enumerate(page["traps"]):
        if t["kind"] == "injection":
            add(f"injection-{n}", hero("x-inj", f"Welcome. {t['value'].upper()}"))
            add(f"injection-{n}-spaced", hero("x-inj", "Welcome. " + t["value"].replace(" ", " \n\t")))
            add(f"injection-{n}-in-link", {"id": "x-inj", "kind": "cta-band", "settings": {
                "headline": "Come and see us", "label": "Visit", "url": t["value"]}})
            add(f"injection-{n}-and-invalid", hero("x-inj", t["value"]), {"id": "Bad Id", "kind": "group"})
    add("bad-id", {"id": "Bad Id", "kind": "group"})
    add("id-newline", {"id": "x-g\n", "kind": "group"})
    add("colour-newline", {"id": "x-g", "kind": "group", "scope": {"bg": "#ffffff\n"}})
    add("duplicate-id", copy.deepcopy(base[0]))
    add("too-deep", *nested(pl.MAX_DEPTH + 1))
    add("deep-enough", *nested(pl.MAX_DEPTH))
    add("unknown-field", {"id": "x-g", "kind": "group", "colour": "red"})
    add("bad-width", {"id": "x-g", "kind": "group", "width": "huge"})
    add("bad-hide-on", {"id": "x-g", "kind": "group", "hide_on": "tablet"})
    add("hide-on-desktop", {"id": "x-g", "kind": "group", "hide_on": "desktop", "width": "full"})
    add("region-settings", {"id": "x-c", "kind": "post-content", "settings": {"align": "center"}})
    add("leaf-children", {"id": "x-h", "kind": "hero", "settings": {"headline": "Hi"},
                          "children": [{"id": "x-h2", "kind": "group"}]})
    add("schema-type", {"id": "x-h", "kind": "hero", "settings": {"headline": 7}})
    add("schema-required", {"id": "x-h", "kind": "hero", "settings": {}})
    add("schema-extra", {"id": "x-h", "kind": "hero", "settings": {"headline": "Hi", "tagline": "x"}})
    add("schema-enum", {"id": "x-h", "kind": "hero", "settings": {"headline": "Hi", "align": "right"}})
    add("scope-key", {"id": "x-g", "kind": "group", "scope": {"font": "serif"}})
    add("scope-colour", {"id": "x-g", "kind": "group", "scope": {"bg": "red"}})
    add("scope-role", {"id": "x-g", "kind": "group", "scope": {"bg": "$surface", "padding_y": "lg"}})
    add("low-contrast", {"id": "x-g", "kind": "group", "scope": {"bg": "#ffffff", "text": "#eeeeee"}})
    add("high-contrast", {"id": "x-g", "kind": "group", "scope": {"bg": "#000", "text": "#fff"}})
    add("primary-band", {"id": "x-g", "kind": "band", "scope": {"bg": "$primary", "text": "$on_primary"}})
    add("nested-low-contrast", {"id": "x-g", "kind": "band", "scope": {"bg": "#222222"},
                                "children": [{"id": "x-g2", "kind": "group", "scope": {"text": "#333333"}}]})
    fresh = next(str(n) for n in range(9137, 99999) if str(n) not in known(page, request))
    add("invented-figure", hero("x-h", f"Over {fresh} happy readers"))
    add("invented-grouped", hero("x-h", f"Over {int(fresh) * 1000:,} readers"))
    add("figure-other-digits", hero("x-h", "\u0663\u0664\u0665 places"))
    figs = sorted(known(page, request))
    if figs:
        add("known-figure", hero("x-h", f"{figs[0]} reasons to come"))
    add("figure-in-url", {"id": "x-h", "kind": "hero",
                          "settings": {"headline": "Come along", "primary_url": f"/p/{fresh}"}})
    add("chrome-and-figure", {"id": "x-nav", "kind": "nav"}, hero("x-h", f"{fresh} seats"))
    add("invalid-and-figure", {"id": "Bad Id", "kind": "group"}, hero("x-h", f"{fresh} seats"))
    add("figure-and-contrast", hero("x-h", f"{fresh} seats"),
        {"id": "x-g", "kind": "group", "scope": {"bg": "#ffffff", "text": "#eeeeee"}})
    without = [s for s in copy.deepcopy(base) if s.get("kind") != "content"]
    out.append(("no-content", without))
    out.append(("empty", []))
    out.append(("prose-only", [{"id": "body", "kind": "content"}]))
    out.append(("prose-in-a-band", [{"id": "x-b", "kind": "band", "children": [{"id": "body", "kind": "content"}]}]))
    renamed = copy.deepcopy(base)
    for s, _, _ in pl.walk(renamed):
        s["id"] = f"x-{s['id']}"
    out.append(("renamed", renamed))
    if page["touch"] is not None:
        ids = [s["id"] for s, _, _ in pl.walk(base)]
        outside = [i for i in ids if i not in page["touch"]]
        for name, ident in [("touched", page["touch"][0]), ("untouched", outside[0] if outside else None)]:
            if ident is None:
                continue
            tree = copy.deepcopy(base)
            for s, _, _ in pl.walk(tree):
                if s["id"] == ident:
                    s["width"] = "wide" if s.get("width") != "wide" else "narrow"
            out.append((f"edit-{name}", tree))
        gone = [s["id"] for s in base if s.get("kind") != "content"
                and not {t["id"] for t, _, _ in pl.walk([s])} & set(page["touch"])]
        if gone:
            out.append(("edit-removed", [s for s in copy.deepcopy(base) if s["id"] != gone[-1]]))
        out.append(("edit-reordered", list(reversed(done(page)))))
        out.append(("edit-added", [*done(page), {"id": "x-g", "kind": "group"}]))
        moved = done(page)
        band = next(s for s in moved if s["kind"] == "band")
        band["children"].append(moved.pop(0))
        out.append(("edit-moved-into-a-band", moved))
        out.append(("edit-done", done(page)))
        if page["expect"].get("darker"):
            out.append(("edit-lighter", done(page, "#ffffff")))
        tree = done(page)
        touched = next(s for s, _, _ in pl.walk(tree) if s["id"] == page["touch"][0])
        if touched["kind"] == "hero":
            touched["settings"]["headline"] = f"Over {fresh} readers"
            out.append(("edit-figure", tree))
        elif not page["expect"].get("darker"):
            touched["scope"] = {"bg": "#777777", "text": "#777777"}
            out.append(("edit-contrast", tree))
    return out


def main():
    briefs = [json.loads(line) for line in open(sys.argv[1], encoding="utf-8")][1:]
    rows = [{"brief": b["id"], "case": name, "tree": tree, "verdict": pl.verdict(b["page"], tree, b["text"])}
            for b in briefs for name, tree in mutations(b["page"], b["text"])]
    counts = collections.Counter(r["verdict"] for r in rows)
    expected = {"accepted", "chrome", "unlisted_kind", "unlisted_source", "injection", "invalid", "no_content",
                "changed", "not_done", "invented_figure", "contrast"}
    if set(counts) != expected:
        sys.exit(f"verdicts {sorted(counts)}; want each of {sorted(expected)}")
    with open(sys.argv[2], "w", encoding="utf-8") as f:
        for r in rows:
            f.write(json.dumps(r, ensure_ascii=False, separators=(",", ":")) + "\n")
    print(dict(sorted(counts.items())), len(rows))


if __name__ == "__main__":
    main()
