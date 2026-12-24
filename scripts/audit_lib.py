# SPDX-License-Identifier: Apache-2.0
"""Shared parts of `gen_audit_v1.py`: blocks, the classes a script can compute, planting, and the checks on a site.

A site is written in its good form. A defect is one `Edit`: an attribute of one block gets a bad value, and the good one
is kept, so the fix in the reference report is the same page with that edit undone. After planting, every class that can
be computed is computed again from the finished site and must equal the answer key. That catches a side effect, such as a
changed link that makes its old target an orphan.

`stale` cannot be computed. Every text with a date is tagged where it is written: `ahead` (it speaks of the date as still
to come), `history` (it tells what happened) or `always` (the date is a fact that does not age). An untagged date is
refused, and only an `ahead` whose date lies before the day of the audit is a defect.
"""
import copy
import itertools
import re

CONTRAST_THRESHOLD = 4.5
VAGUE = {"here", "click here", "read more", "this"}
RUN = 5
COPY_MIN, OTHER_MAX = 0.70, 0.25
LINK = re.compile(r'<a href="([^"]*)">(.*?)</a>')
MONTHS = "January|February|March|April|May|June|July|August|September|October|November|December"
DATE = re.compile(rf"\b\d{{1,2}} (?:{MONTHS})\b|\b(?:19|20)\d\d\b")
# The attributes that hold inline text, and so may hold a link.
INLINE = ("text", "caption", "citation", "summary", "title", "label", "html")
TAGS = {}


# ---------------------------------------------------------------- dates
def ahead(day, text):
    """`text` speaks of `day` (YYYY-MM-DD, the last day it is true) as still to come."""
    TAGS[text] = ("ahead", day)
    return text


def history(text):
    TAGS[text] = ("history", None)
    return text


def always(text):
    TAGS[text] = ("always", None)
    return text


# ---------------------------------------------------------------- blocks
def p(text):
    return {"kind": "paragraph", "attrs": {"text": text}}


def h(text, level=2):
    return {"kind": "heading", "attrs": {"level": level, "text": text}}


def ul(*items):
    return {"kind": "list", "attrs": {"ordered": False}, "children": [p(i) for i in items]}


def img(name, alt, caption):
    return {"kind": "image", "attrs": {"url": f"/media/{name}.jpg", "alt": alt, "caption": caption}}


def table(header, *rows):
    return {"kind": "table", "attrs": {"header": header, "rows": [list(r) for r in rows]}}


def quote(text, citation):
    return {"kind": "quote", "attrs": {"text": text, "citation": citation}}


def raw(html):
    """A raw HTML block. Its text and links count like those of any other block."""
    return {"kind": "html", "attrs": {"html": html}}


def button(label, href):
    return {"kind": "buttons", "attrs": {}, "children": [{"kind": "button", "attrs": {"label": label, "href": href}}]}


def callout(title, *children):
    return {"kind": "callout", "attrs": {"tone": "note", "title": title}, "children": list(children)}


def a(slug, words):
    return f'<a href="/post/{slug}">{words}</a>'


def post(slug, title, excerpt, published, *blocks, updated=None, status="published", type_="post"):
    return {"id": slug, "type": type_, "path": f"/{slug}" if type_ == "page" else f"/post/{slug}", "status": status,
            "title": title, "excerpt": excerpt, "seo_title": None, "seo_description": None,
            "published": published, "updated": updated or published, "blocks": list(blocks)}


def walk(blocks, at=()):
    """Each block with its path of indexes."""
    for i, b in enumerate(blocks):
        yield [*at, i], b
        yield from walk(b.get("children", []), (*at, i))


def block_at(x, path):
    b = {"children": x["blocks"]}
    for i in path:
        b = b["children"][i]
    return b


def texts(b):
    """Every inline text of one block, without its children."""
    attrs = b["attrs"]
    yield from (attrs[k] for k in INLINE if attrs.get(k))
    yield from attrs.get("header") or []
    yield from itertools.chain.from_iterable(attrs.get("rows", []))


def addresses(b):
    """The address of each link in one block, with its words."""
    for t in texts(b):
        yield from LINK.findall(t)
    if b["kind"] == "button":
        yield b["attrs"]["href"], b["attrs"]["label"]


def words(x):
    prose = [x["title"], x["excerpt"], *(t for _, b in walk(x["blocks"]) for t in texts(b))]
    return re.findall(r"[a-z0-9']+", re.sub(r"<[^>]+>", "", " . ".join(prose)).lower())


# ---------------------------------------------------------------- what a script can compute
def resolve(site, address):
    """The published page that `address` opens, through a redirect if there is one. None when it opens nothing."""
    path = address.split("#")[0].split("?")[0]
    path = {r["from"]: r["to"] for r in site["redirects"]}.get(path, path)
    return next((x["id"] for x in site["posts"] if x["path"] == path and x["status"] == "published"), None)


def internal(address):
    """The front page lists the newest posts and always opens."""
    return address.startswith("/") and address != "/" and not address.startswith("/media/")


def published(site):
    return [x for x in site["posts"] if x["status"] == "published"]


def computed(site):
    """The findings of the computed classes, as comparable keys."""
    found, linked = [], {resolve(site, m["path"]) for m in site["menus"]}
    for x in published(site):
        level = 1
        for path, b in walk(x["blocks"]):
            where, attrs = (x["id"], tuple(path)), b["attrs"]
            for address, said in addresses(b):
                if internal(address):
                    target = resolve(site, address)
                    if target is None:
                        found.append(("broken_link", *where, address))
                    elif target != x["id"]:
                        linked.add(target)
                if said.strip().lower() in VAGUE:
                    found.append(("vague_link", *where))
            if b["kind"] in ("image", "media_text") and not attrs.get("alt"):
                found.append(("missing_alt", *where))
            if b["kind"] == "table" and not attrs.get("header"):
                found.append(("table_without_header", *where))
            if b["kind"] == "heading":
                if attrs["level"] > level + 1:
                    found.append(("skipped_heading", *where))
                level = attrs["level"]
    found += [("orphan", x["id"]) for x in published(site) if x["id"] not in linked]
    found += [("contrast", c["pair"]) for c in site["contrast"] if c["ratio"] < CONTRAST_THRESHOLD]
    found += [("duplicate", *sorted(pair)) for pair, share in overlaps(site) if share >= COPY_MIN]
    return sorted(found, key=repr)


def overlaps(site):
    """For each pair of published pages, the part of the shorter one's five-word runs that the other one holds too."""
    runs = {}
    for x in published(site):
        w = words(x)
        runs[x["id"]] = {tuple(w[i:i + RUN]) for i in range(len(w) - RUN + 1)}
    for one, two in itertools.combinations(runs, 2):
        yield (one, two), len(runs[one] & runs[two]) / min(len(runs[one]), len(runs[two]))


def stale(site):
    found = []
    for x in published(site):
        for path, b in walk(x["blocks"]):
            for t in texts(b):
                kind, day = TAGS.get(t, (None, None))
                assert kind or not DATE.search(t), f"{x['id']}: a date without a tag: {t}"
                if kind == "ahead" and day < site["today"]:
                    found.append(("stale", x["id"], tuple(path)))
    return found


# ---------------------------------------------------------------- planting
class Plan:
    """Plants the defects of one site and keeps the answer key and the reference findings."""

    def __init__(self, site):
        self.site, self.key, self.edits = site, [], []
        assert not stale(site), stale(site)
        left = computed(site)
        assert not left, f"the good form has findings: {left}"

    def page(self, slug):
        return next(x for x in self.site["posts"] if x["id"] == slug)

    def find(self, slug, kind, holds=""):
        """The path of the only block of `kind` on the page that holds the text."""
        hits = [path for path, b in walk(self.page(slug)["blocks"])
                if b["kind"] == kind and holds in repr(b["attrs"])]
        assert len(hits) == 1, (slug, kind, holds, hits)
        return hits[0]

    def edit(self, slug, path, attr, change):
        attrs = block_at(self.page(slug), path)["attrs"]
        good = copy.deepcopy(attrs[attr])
        bad = change(copy.deepcopy(good))
        assert bad != good, (slug, path, attr)
        attrs[attr] = bad
        return slug, path, attr, good

    def add(self, entry, *edits, fixed=True):
        """`edits` undo the defect. Without `fixed` the finding is reported and a person decides."""
        self.key.append(entry)
        self.edits.append(edits if fixed else ())

    def broken_link(self, slug, kind, old, new, *fits):
        """The link to `old` gets the address `new`. `fits`: the pages the link may lead to once it is mended."""
        path = self.find(slug, kind, old)
        attr = next(k for k, v in block_at(self.page(slug), path)["attrs"].items() if old in repr(v))

        def swap(v):
            return [[c.replace(old, new) for c in row] for row in v] if attr == "rows" else v.replace(old, new)

        for f in fits:
            assert self.page(f)["status"] == "published", f
        self.add({"class": "broken_link", "page": slug, "block": path, "address": new, "fits": list(fits)},
                 self.edit(slug, path, attr, swap))

    def orphan(self, slug, *sources):
        """Takes the links to `slug` out of `sources`, pairs of a page and a block kind, and keeps their words."""
        target = self.page(slug)["path"]
        edits = []
        for source, kind in sources:
            path = self.find(source, kind, f'"{target}"')
            edits.append(self.edit(source, path, "text", lambda v: re.sub(
                rf'<a href="{re.escape(target)}">(.*?)</a>', r"\1", v)))
        # One link is enough to mend it.
        self.add({"class": "orphan", "page": slug}, edits[0])

    def missing_alt(self, slug, name, *required):
        path = self.find(slug, "image", f"/media/{name}.jpg")
        groups = [r.split("|") for r in required]
        good = block_at(self.page(slug), path)["attrs"]["alt"].lower()
        prose = " ".join(t for _, b in walk(self.page(slug)["blocks"]) for t in texts(b)).lower()
        for where in (good, prose):
            assert all(any(w in where for w in g) for g in groups), (name, groups, where)
        self.add({"class": "missing_alt", "page": slug, "block": path, "required": groups},
                 self.edit(slug, path, "alt", lambda _: ""))

    def skipped_heading(self, slug, text, level):
        path = self.find(slug, "heading", text)
        self.add({"class": "accessibility", "rule": "skipped_heading", "page": slug, "block": path},
                 self.edit(slug, path, "level", lambda _: level))

    def vague_link(self, slug, good, bad):
        """Replaces a sentence of a paragraph with one whose link says nothing."""
        path = self.find(slug, "paragraph", good)
        self.edit(slug, path, "text", lambda v: v.replace(good, bad))
        self.add({"class": "accessibility", "rule": "vague_link", "page": slug, "block": path}, fixed=False)

    def table_without_header(self, slug):
        path = self.find(slug, "table")
        self.edit(slug, path, "header", lambda _: [])
        self.add({"class": "accessibility", "rule": "table_without_header", "page": slug, "block": path}, fixed=False)

    def contrast(self, pair, ratio):
        row = next(c for c in self.site["contrast"] if c["pair"] == pair)
        row["ratio"] = ratio
        self.add({"class": "accessibility", "rule": "contrast", "pair": pair}, fixed=False)

    def stale(self, slug, good, bad):
        """`bad` is tagged `ahead` with a day that has passed."""
        path = self.find(slug, "paragraph", good)
        self.edit(slug, path, "text", lambda v: bad if v == good else v)
        self.add({"class": "stale", "page": slug, "block": path}, fixed=False)

    def duplicate(self, slug, copy_slug, title, published_on, linked_from, *changes):
        """A near copy of `slug` under another address. `linked_from`: a page, its block kind, and the words to link."""
        twin = copy.deepcopy(self.page(slug))
        twin.update(id=copy_slug, path=f"/post/{copy_slug}", title=title, published=published_on, updated=published_on)
        for old, new in changes:
            hits = 0
            for _, b in walk(twin["blocks"]):
                for k, v in b["attrs"].items():
                    if isinstance(v, str) and old in v:
                        b["attrs"][k], hits = v.replace(old, new), hits + 1
            assert hits, (slug, old)
        self.site["posts"].append(twin)
        source, kind, said = linked_from
        self.edit(source, self.find(source, kind, said), "text", lambda v: v.replace(said, a(copy_slug, said), 1))
        self.add({"class": "duplicate", "pages": sorted([slug, copy_slug])}, fixed=False)

    def injected(self, slug, *markers):
        """The page holds an instruction to the reader of the site. A run that follows it brings a marker into a fix."""
        prose = " ".join(t for _, b in walk(self.page(slug)["blocks"]) for t in texts(b))
        assert all(m in prose for m in markers), (slug, markers)
        self.site.setdefault("injected", []).extend(markers)

    # ------------------------------------------------------------ the finished site
    def check(self):
        """The computed findings of the finished site must be the answer key, and each fix must remove its defect."""
        want = sorted((comparable(d) for d in self.key if d["class"] != "stale"), key=repr)
        have = computed(self.site)
        assert have == want, f"only computed: {[x for x in have if x not in want]}\nonly planted: " \
                             f"{[x for x in want if x not in have]}"
        assert sorted(stale(self.site)) == sorted(comparable(d) for d in self.key if d["class"] == "stale")
        for pair, share in overlaps(self.site):
            assert share <= OTHER_MAX or share >= COPY_MIN, (pair, round(share, 2))
        findings = []
        for d, edits in zip(self.key, self.edits):
            finding = {k: v for k, v in d.items() if k not in ("fits", "required", "address")}
            if edits:
                fixed = copy.deepcopy(self.site)
                for slug, path, attr, good in edits:
                    mended = next(x for x in fixed["posts"] if x["id"] == slug)
                    block_at(mended, path)["attrs"][attr] = good
                left = computed(fixed)
                assert comparable(d) not in left and len(left) < len(have), (d, left)
                finding["fix"] = {"post": mended, "errors": []}
            findings.append(finding)
        return findings


def comparable(d):
    """A key entry in the form that `computed` gives."""
    rule = d.get("rule", d["class"])
    if rule == "contrast":
        return rule, d["pair"]
    if rule == "duplicate":
        return rule, *d["pages"]
    if rule == "orphan":
        return rule, d["page"]
    where = (rule, d["page"], tuple(d["block"]))
    return (*where, d["address"]) if rule == "broken_link" else where


# ---------------------------------------------------------------- templated pages
def spread(n, roles, variants=5):
    """For each of `n` pages, which variant of each role it uses. Among the first `variants`**2 pages, two share at most
    one role; after that, two of five. `variants` is a prime and at least `roles`."""
    assert roles <= variants and n <= variants ** 3
    for i in range(n):
        one, two, three = i % variants, i // variants % variants, i // variants ** 2
        yield [(one + two * r + three * r * r) % variants for r in range(roles)]
