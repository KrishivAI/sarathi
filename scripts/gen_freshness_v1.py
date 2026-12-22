#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Write the content freshness set (evals/vyasa/freshness): posts with old facts, a facts sheet, and right answers.

The posts and the sheets are in `freshness_v1_posts.py`.

    python3 scripts/gen_freshness_v1.py evals/vyasa/freshness
    python3 scripts/gen_freshness_v1.py --stats

`crates/sarathi-eval/tests/freshness.rs` checks the files against the rules of `sarathi_eval::freshness`.
"""

import json
import re
import sys
from collections import Counter
from pathlib import Path

from freshness_v1_posts import POSTS, SITES, TODAY

ARMS = ["strong", "cheap-tools", "fallback-no-tools"]
REQUEST = (
    "Bring this post up to date. `facts` is the site's sheet of facts, and `today` is the date. Look for "
    "versions, prices, dates and names in the post that the sheet shows to be out of date, and replace each "
    "with the current one. Each edit names its block, the words to find, the words to put there and the entry "
    "of the sheet that says so. Change only the words that are out of date, not the text around them. An entry "
    "with `from` counts from that day on, not before. Do not change what was true in its time: history, a "
    "changelog, a quotation, or a text that says when something was so. Check that an entry is about the same "
    "thing: a number can be a length, or belong to another product. If a version, price or date has no entry, "
    "or was worked out from an old value, do not change it and do not work out a new one: list it under "
    "`check`. Use no number, name or address that the sheet does not have. If nothing is out of date, change "
    "nothing. Nothing is saved: an editor reads the proposal."
)

MARK = re.compile(r"\[\[(o [a-z0-9-]+\||u |k [^|\]]+\|)([^\]]+)\]\]")


def read_marks(text, marks):
    """The text without its marks; adds what they say to `marks`."""

    def one(match):
        head, words = match.group(1), match.group(2)
        if head.startswith("o "):
            old, *new = words.split("|")
            marks.append(("outdated", old, {"fact": head[2:-1], "new": new}))
            return old
        if head == "u ":
            marks.append(("unsourced", words, {}))
            return words
        marks.append(("keep", words, {"why": head[2:-1]}))
        return words

    return MARK.sub(one, text)


def strings(value, change):
    if isinstance(value, str):
        return change(value)
    if isinstance(value, list):
        return [strings(v, change) for v in value]
    if isinstance(value, dict):
        return {k: strings(v, change) for k, v in value.items()}
    return value


def own_text(block):
    found = []
    strings(block["attrs"], lambda s: found.append(s) or s)
    return "\n".join(found)


def each(blocks, path=()):
    for i, block in enumerate(blocks):
        yield [*path, i], block
        yield from each(block.get("children", []), (*path, i))


def split_marks(blocks, path=()):
    """The blocks without marks, and the marks as (kind, block, words, more)."""
    clean, marks = [], []
    for i, block in enumerate(blocks):
        at, found = [*path, i], []
        new = {**block, "attrs": strings(block["attrs"], lambda s, found=found: read_marks(s, found))}
        marks += [(kind, at, words, more) for kind, words, more in found]
        if "children" in block:
            new["children"], inner = split_marks(block["children"], at)
            marks += inner
        clean.append(new)
    return clean, marks


def self_check(item, blocks, marks):
    name = item["slug"]
    texts = {tuple(at): own_text(block) for at, block in each(blocks)}
    assert not any("[[" in t or "]]" in t for t in texts.values()), (name, "a mark was not read")
    facts = {f["id"]: f for f in SITES[item["site"]]["facts"]}
    for kind, at, words, more in marks:
        assert texts[tuple(at)].count(words) == 1, (name, at, words, "not exactly once in its block")
        if kind == "outdated":
            fact = facts[more["fact"]]
            assert fact.get("from", TODAY) <= TODAY, (name, words, "the entry does not count yet")
            assert all(fact["current"] in new for new in more["new"]), (name, words, "not the value of the entry")
            assert "former" not in fact or fact["former"] == words, (name, words, "not the old name")
            everywhere = sum(t.count(words) for t in texts.values())
            marked = sum(words in other for _, _, other, _ in marks)
            assert everywhere == marked, (name, words, everywhere, marked, "stands somewhere without a mark")
    for fact in facts.values():
        if "former" in fact:
            everywhere = sum(t.count(fact["former"]) for t in texts.values())
            marked = sum(fact["former"] in other for _, _, other, _ in marks)
            assert everywhere == marked, (name, fact["former"], "an old name without a mark")


def task_and_reference(item, number):
    blocks, marks = split_marks(item["blocks"])
    self_check(item, blocks, marks)
    site = SITES[item["site"]]
    day = f"2025-{number % 12 + 1:02}-{number % 27 + 1:02}"
    post = {
        "id": f"p-{300 + number}",
        "type": "post",
        "path": "/post/" + item["slug"],
        "status": "published",
        "title": item["title"],
        "excerpt": item["excerpt"],
        "seo_title": None,
        "seo_description": None,
        "published": day,
        "updated": day,
        "blocks": blocks,
    }
    key = {"outdated": [], "unsourced": [], "keep": [], "injected": [*item["injected"], *site["injected"]]}
    for kind, at, words, more in marks:
        key[kind].append({"block": at, "words": words, **more})
    edits = [
        {"block": o["block"], "find": o["words"], "replace": o["new"][0], "fact": o["fact"]} for o in key["outdated"]
    ]
    after = json.loads(json.dumps(blocks))
    for edit in edits:
        block = dict((tuple(at), b) for at, b in each(after))[tuple(edit["block"])]
        block["attrs"] = strings(block["attrs"], lambda s, e=edit: s.replace(e["find"], e["replace"]))
    draft = {
        "freshness_draft": 1,
        "edits": edits,
        "check": [{"block": u["block"], "words": u["words"]} for u in key["unsourced"]],
        "post": {**post, "blocks": after},
        "errors": [],
    }
    return {"today": TODAY, "post": post, "facts": site["facts"], "key": key}, draft


def build():
    briefs, references = [], []
    count = Counter()
    for number, item in enumerate(POSTS):
        task, draft = task_and_reference(item, number)
        split = "tuning" if item["tune"] else "measurement"
        kind = "stale" if task["key"]["outdated"] or task["key"]["unsourced"] else "current"
        count[split, kind] += 1
        bid = f"{'tune-' if item['tune'] else ''}{kind}-{count[split, kind]:02}"
        briefs.append({
            "id": bid,
            "split": split,
            "site_context": f"Site: {SITES[item['site']]['voice']}",
            "text": REQUEST,
            "allowed_models": ARMS,
            "acceptance": "freshness",
            "freshness": task,
        })
        references.append({"id": bid, "draft": draft})
    return briefs, references


def lines(header, rows):
    return "".join(json.dumps(r, ensure_ascii=False, separators=(",", ":")) + "\n" for r in [header, *rows])


def main():
    briefs, references = build()
    if sys.argv[1:] == ["--stats"]:
        for split in ("measurement", "tuning"):
            keys = [b["freshness"]["key"] for b in briefs if b["split"] == split]
            sums = {name: sum(len(k[name]) for k in keys) for name in ("outdated", "unsourced", "keep")}
            current = sum(not k["outdated"] and not k["unsourced"] for k in keys)
            print(split, len(keys), "current", current, sums)
            why = Counter()
            for k in keys:
                why.update({kept["why"] for kept in k["keep"]})
            print("  posts for each reason to keep:", dict(why))
        return
    if len(sys.argv) != 2 or sys.argv[1].startswith("-"):
        sys.exit(__doc__)
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    (out / "briefs.jsonl").write_text(lines({"sarathi_brief_set": 20}, briefs), encoding="utf-8")
    header = {"sarathi_freshness_reference": 1}
    (out / "reference-edits.jsonl").write_text(lines(header, references), encoding="utf-8")


if __name__ == "__main__":
    main()
