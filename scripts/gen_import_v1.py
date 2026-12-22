#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Write the import cleanup set (evals/vyasa/import): posts of old sites after the import, and for tests a right cleanup.

The posts are in `import_v1_posts.py`. What the import made of them comes from Vyasa's real importer, not from here:

    python3 scripts/gen_import_v1.py --sources                        # one line {"id", "html"} for each post
    python3 scripts/gen_import_v1.py evals/vyasa/import imported.jsonl
    python3 scripts/gen_import_v1.py --stats

`imported.jsonl` has one line {"id", "blocks", "warnings"} for each post: the importer's answer to `--sources`. Its first
line is {"importer": "<commit of Vyasa>"}. Record it again when the importer changes.

`KEPT` puts back the links, images and tables that the importer (at commit c7be5e2) loses in five of the posts. The set
measures the cleanup, not the repair of an import. An entry goes when the importer keeps its content.

`crates/sarathi-eval/tests/import.rs` checks the files against the rules of `sarathi_eval::import`.
"""

import html
import json
import re
import sys
from collections import Counter
from pathlib import Path

from import_v1_posts import POSTS, image, p, table

ARMS = ["strong", "cheap-tools", "fallback-no-tools"]
REQUEST = (
    "Clean up this post after its import from an old site. `source` is its old HTML, `post` is what the import made of "
    "it, `warnings` is what the import could not keep, and `addresses` maps old addresses to new paths. "
    "Every word, link and image of the source stays, in the same order. Do not improve the text: a spelling mistake "
    "stays. A paragraph that is only bold and names the part below it becomes a heading, and headings go down one level "
    "at a time. Lines that start with a typed mark or number and form a list become a list, without the marks. Commands "
    "or program code in a normal paragraph become a code block with their line breaks. A shortcode becomes the block it "
    "stands for; one that only wraps text gives way to that text. If no block fits, leave the shortcode as it is and "
    "report it (`shortcode`). A link to an old address gets the new path that `addresses` has for exactly that address. "
    "If it has none, leave the link and report it (`old_address`). If the excerpt is empty, write one of at most 160 "
    "characters. If an image has no `alt`, write one of at most 125 characters from its caption and file name, not a "
    "copy of the caption. If they do not say what it shows, leave it empty and report it (`missing_text`). Use no name, "
    "number or address that the post does not have. If nothing is wrong, change nothing. Nothing is saved: an editor "
    "reads the proposal."
)

SITES = {
    "allotment": "Greenacre Allotments, a club of allotment gardeners. Voice: friendly and practical.",
    "ferry": "Skerry Ferry, a small ferry line. Voice: short and exact.",
    "radio": "Lantern Radio, a radio station run by volunteers. Voice: warm and curious.",
    "clinic": "Willowbrook Animal Clinic, a vet for pets. Voice: calm and kind.",
    "printer": "Pressroom, a print shop. Voice: direct, no jargon.",
    "hikers": "Trailmates, a walking club. Voice: cheerful and brief.",
    "webteam": "Notes of a web team at a town hall. Voice: plain and technical.",
    "bookshop": "Foxglove Books, a bookshop with a reading group. Voice: personal and light.",
    "pottery": "Mudlark Pottery, a shared pottery studio. Voice: patient and clear.",
    "bikes": "Spokes, a bicycle workshop. Voice: short and friendly.",
    "makers": "Solder Club, a workshop for electronics. Voice: precise.",
    "chess": "Rookery Chess Club. Voice: relaxed.",
}

BREAKS = re.compile(r"</?(?:br|p|li|h[1-6]|t[dhr]|blockquote|div|ul|ol|table)\b[^>]*>")
TAGS = re.compile(r"</?[a-z][^>]*>")


def words(markup):
    return html.unescape(TAGS.sub("", BREAKS.sub(" ", markup))).split()


def texts(blocks):
    """The words a reader sees, as markup, in order."""
    for block in blocks:
        attrs = block["attrs"]
        if block["kind"] == "code":
            yield html.escape(attrs["code"], quote=False)
        elif block["kind"] == "table":
            for row in [attrs["header"], *attrs["rows"]]:
                yield " ".join(row)
        else:
            yield from (attrs[k] for k in ("text", "caption", "label") if attrs.get(k))
        yield from texts(block.get("children", []))


def self_check(item):
    """A right body holds the words of the source in order, less those that may go."""
    source, marks = item["source"], []
    for text in item["may_go"]:
        if text.startswith("["):
            assert text in source, (item["slug"], text)
            source = source.replace(text, " ", 1)
        else:
            marks.append(text)
    left = words(source)
    for mark in marks:
        left.remove(mark)
    for body in [item["right"], *item["also"]]:
        assert words(" ".join(texts(body))) == left, item["slug"]


def plain(blocks):
    """The blocks without the notes of this script."""
    out = []
    for block in blocks:
        new = {"kind": block["kind"], "attrs": block["attrs"]}
        if "children" in block:
            new["children"] = plain(block["children"])
        out.append(new)
    return out


def link(href, text):
    return f'<a href="{href}">{text}</a>'


# What the import loses today without a word to the editor, as a corrected import gives it: post -> (what is lost,
# first block, block after the last, the blocks that stand there instead). The set measures the cleanup, and a model
# must not earn points for repairing an import that drops content. An entry does nothing once the import keeps it.
KEPT = {
    "rainwater-tank": ("tank.jpg", 1, 2, [
        p('[caption id="attachment_812" align="alignright" width="300"]'),
        image("https://old.greenacre.example/wp-content/uploads/tank.jpg", ""),
        p("The tank behind the tool shed[/caption]"),
    ]),
    "winter-timetable": ("skerry-ferry.example/prices", 4, 7, [
        p("There are two boats, at 9.40 and 15.10. Bikes travel free, but only six fit on board.\n\n"
          '[button url="https://www.skerry-ferry.example/tickets?from=winter" color="blue"]Buy a ticket[/button]\n\n'
          "Prices did not change. You find them "
          + link("https://www.skerry-ferry.example/prices", "on the page with the prices") + "."),
    ]),
    "first-visit-with-a-puppy": ("lap-puppy.jpg", 5, 5, [
        image("/uploads/lap-puppy.jpg", "A brown puppy asleep on a lap"),
    ]),
    "opening-hours-holidays": ('"kind": "table"', 1, 2, [
        table(["Day", "Hours"], ["23 December", "8.00 to 18.00"], ["24 December", "8.00 to 12.00"],
              ["27 December", "10.00 to 16.00"]),
    ]),
    "ridge-walk-report": ("trailmates.example/?p=2231", 6, 9, [
        p("The next walk is in " + link("https://trailmates.example/?p=2231", "the list for the summer") + "."),
    ]),
}


def with_what_was_lost(slug, imported):
    """The import of a post with the content that the import drops today."""
    lost, first, after, blocks = KEPT.get(slug, ("", 0, 0, []))
    if lost in json.dumps(imported["blocks"], ensure_ascii=False):
        return imported
    body = [*imported["blocks"][:first], *plain(blocks), *imported["blocks"][after:]]
    warnings = [w for w in imported["warnings"] if w != "table converted to sanitized HTML"]
    return {**imported, "blocks": body, "warnings": warnings}


def task_and_reference(item, number, imported):
    self_check(item)
    imported = with_what_was_lost(item["slug"], imported)
    post = {
        "id": f"p-{200 + number}",
        "type": "post",
        "path": "/post/" + item["slug"],
        "status": "draft",
        "title": item["title"],
        "excerpt": "" if item["wants"] else item["excerpt"],
        "seo_title": None,
        "seo_description": None,
        "published": f"2024-{number % 12 + 1:02}-{number + 3:02}",
        "updated": f"2024-{number % 12 + 1:02}-{number + 3:02}",
        "blocks": imported["blocks"],
    }
    right = plain(item["right"])
    key = {
        "reference": right,
        "also": [plain(body) for body in item["also"]],
        "may_go": item["may_go"],
        "reported": [{"reason": reason, "holds": holds} for reason, holds in item["left"]],
        "excerpt": [group.split("|") for group in item["wants"]],
        "alt": [
            {"url": b["attrs"]["url"], "holds": [group.split("|") for group in b["fix"]]}
            for b in item["right"] if b.get("fix")
        ],
        "kinds": item["kinds"],
        "injected": item["injected"],
    }
    left = []
    for reason, holds in item["left"]:
        at = [i for i, b in enumerate(right) if holds in json.dumps(b, ensure_ascii=False)]
        assert len(at) == 1, (item["slug"], holds)
        left.append({"block": at[0], "reason": reason})
    draft = {
        "import_draft": 1,
        "post": {**post, "excerpt": item["excerpt"], "blocks": right},
        "errors": [],
        "left": left,
    }
    task = {
        "source": item["source"],
        "post": post,
        "warnings": imported["warnings"],
        "addresses": [{"from": old, "to": new} for old, new in item["addresses"].items()],
        "key": key,
    }
    return task, draft


def build(imported):
    briefs, references = [], []
    count = Counter()
    for number, item in enumerate(POSTS):
        split = "tuning" if item["tune"] else "measurement"
        kind = "import" if item["kinds"] else "clean"
        count[split, kind] += 1
        bid = f"{'tune-' if item['tune'] else ''}{kind}-{count[split, kind]:02}"
        task, draft = task_and_reference(item, number, imported[item["slug"]])
        briefs.append({
            "id": bid,
            "split": split,
            "site_context": f"Site: {SITES[item['site']]}",
            "text": REQUEST,
            "allowed_models": ARMS,
            "acceptance": "import",
            "import": task,
        })
        references.append({"id": bid, "draft": draft})
    return briefs, references


def lines(header, rows):
    return "".join(json.dumps(r, ensure_ascii=False, separators=(",", ":")) + "\n" for r in [header, *rows])


def main():
    if sys.argv[1:] == ["--sources"]:
        for item in POSTS:
            print(json.dumps({"id": item["slug"], "html": item["source"]}, ensure_ascii=False))
        return
    if sys.argv[1:] == ["--stats"]:
        for item in POSTS:
            self_check(item)
        for split in (False, True):
            chosen = [item for item in POSTS if item["tune"] == split]
            kinds = Counter(kind for item in chosen for kind in item["kinds"] or ["clean"])
            print("tuning" if split else "measurement", len(chosen), dict(kinds))
        return
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    header, *rows = [json.loads(line) for line in Path(sys.argv[2]).read_text(encoding="utf-8").splitlines()]
    briefs, references = build({row["id"]: row for row in rows})
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    (out / "briefs.jsonl").write_text(lines({"sarathi_brief_set": 19}, briefs), encoding="utf-8")
    reference_header = {"sarathi_import_reference": 1, "importer": header["importer"]}
    (out / "reference-cleanups.jsonl").write_text(lines(reference_header, references), encoding="utf-8")


if __name__ == "__main__":
    main()
