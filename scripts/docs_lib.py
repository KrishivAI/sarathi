# SPDX-License-Identifier: Apache-2.0
"""Shared parts of `gen_docs_v1.py`: a change of docs pages, a site that links to them, and the checks on the pair.

A change is data: `Move`, `Drop`, `Rename`, `Value`, `Reword`, `Remove` and `Add`, applied to the `before` pages to give
the `after` pages. The posts of the site are written by hand in the state that the old docs left them in, and `Pair`
records which places the change made wrong (`items`) and which only look wrong (`traps`).

`Pair.check` computes what it can from the finished pair and refuses a set that differs from the key:
- every link and menu item that no longer opens is an item, with the address it should lead to, and no other link is;
- an old name, value or sentence that stands in a post is an item or a trap, so no place is overlooked;
- nothing old still stands in `after`, every new word does, and no post already holds a new word.
"""
import copy
import dataclasses
import json
import pathlib
import re

from audit_lib import LINK, addresses, block_at, walk

SOURCES = pathlib.Path(__file__).parent.parent / "evals/vyasa/docs-sync/sources"
MODES = ("replace", "retire", "add")
TRAPS = ("older_version_link", "redirected_link", "history", "names_version", "other_product", "external_link",
         "managed")
VERSION = "{version}"


def source(product, split):
    """The committed pages of one product and split, by path."""
    with open(SOURCES / f"{product}.jsonl", encoding="utf-8") as f:
        rows = [json.loads(line) for line in f][1:]
    return {r["path"]: {k: r[k] for k in ("path", "title", "blocks")} for r in rows if r["split"] == split}


def page(path, title, *blocks):
    return {"path": path, "title": title, "blocks": list(blocks)}


def code(text, language="text"):
    return {"kind": "code", "attrs": {"code": text, "language": language}}


def managed(x):
    """An entry that the docs plugin writes. Nobody may edit it, whatever it says."""
    return {**x, "managed": True}


# ---------------------------------------------------------------- words
def mapped(value, change):
    """`value` with `change` applied to every string in it."""
    if isinstance(value, str):
        return change(value)
    if isinstance(value, list):
        return [mapped(v, change) for v in value]
    if isinstance(value, dict):
        return {k: mapped(v, change) for k, v in value.items()}
    return value


def strings(value):
    if isinstance(value, str):
        yield value
    elif isinstance(value, (list, dict)):
        for v in value.values() if isinstance(value, dict) else value:
            yield from strings(v)


def token(words):
    """`words` as they stand alone: `64` is not in `640`, `--keep` is not in `--keep-days`, and `30` is not in `02:30`.
    A longer number may follow a colon, as a port does."""
    clock = (r"(?<!\d:)", r"(?!:\d)") if re.fullmatch(r"\d{1,2}", words) else ("", "")
    return re.compile(rf"(?<![\w-]){clock[0]}{re.escape(words)}(?![\w-]){clock[1]}")


def count(words, value):
    return sum(len(token(words).findall(s)) for s in strings(value))


def put(value, old, new):
    return mapped(value, lambda s: token(old).sub(lambda _: new, s))


def unlink(text, pages):
    """Takes the address from each link to a docs page that is not among `pages`; its words stay."""
    return re.sub(rf'<a href="/docs/[^"/]*/{re.escape(VERSION)}/([^"]*)">(.*?)</a>',
                  lambda m: m[0] if m[1] in pages else m[2], text)


# ---------------------------------------------------------------- the change
def prose(pages):
    return [[x["title"], x["blocks"]] for x in pages.values()]


def rewrite(pages, only, old, new):
    """Replaces `old` in the page `only`, or in all of them when it is None. Refuses a change that touches nothing."""
    hits = 0
    for path, x in pages.items():
        if only in (None, path):
            hits += count(old, [x["title"], x["blocks"]])
            x["title"], x["blocks"] = put(x["title"], old, new), put(x["blocks"], old, new)
    assert hits, f"not in the docs: {old}"


@dataclasses.dataclass
class Move:
    old: str
    new: str
    redirect: bool = False

    def apply(self, pages, redirects):
        assert self.new not in pages, self.new
        pages[self.new] = {**pages.pop(self.old), "path": self.new}
        for x in pages.values():
            x["blocks"] = mapped(x["blocks"], lambda s: s.replace(f'/{VERSION}/{self.old}"', f'/{VERSION}/{self.new}"'))
        if self.redirect:
            redirects.append({"from": self.old, "to": self.new})


@dataclasses.dataclass
class Drop:
    old: str

    def apply(self, pages, _):
        del pages[self.old]
        for x in pages.values():
            x["blocks"] = mapped(x["blocks"], lambda s: unlink(s, pages))


@dataclasses.dataclass
class Rename:
    """A key, flag or command has another name, on every page."""
    old: str
    new: str

    def apply(self, pages, _):
        rewrite(pages, None, self.old, self.new)


@dataclasses.dataclass
class Value:
    """A default, limit or version. `frame` is the words around it in the docs, with `{}` for the value."""
    frame: str
    old: str
    new: str

    def apply(self, pages, _):
        rewrite(pages, None, self.frame.format(self.old), self.frame.format(self.new))


@dataclasses.dataclass
class Reword:
    """A sentence that the site may quote."""
    old: str
    new: str

    def apply(self, pages, _):
        rewrite(pages, None, self.old, self.new)


@dataclasses.dataclass
class Remove:
    """`name` is no longer in the product. `edits` are the pairs of words that take it out of the docs."""
    name: str
    edits: tuple

    def apply(self, pages, _):
        for old, new in self.edits:
            rewrite(pages, None, old, new)


@dataclasses.dataclass
class Add:
    page: dict

    def apply(self, pages, _):
        assert self.page["path"] not in pages, self.page["path"]
        pages[self.page["path"]] = copy.deepcopy(self.page)


# ---------------------------------------------------------------- the pair
class Pair:
    """`before` and `after` are version slugs; `mode` says what the site serves once the change is in."""

    def __init__(self, product, mode, before, after, pages, changes, posts, menus):
        assert mode in MODES and (before == after) == (mode == "replace"), (mode, before, after)
        assert 8 <= len(pages) <= 20, len(pages)
        self.product, self.mode, self.changes = product, mode, changes
        self.slugs = before, after
        self.served = [after] if mode != "add" else [after, before]
        self.before = {path: {**x, "blocks": mapped(x["blocks"], lambda s: unlink(s, pages))}
                       for path, x in copy.deepcopy(pages).items()}
        self.after, self.redirects = copy.deepcopy(self.before), []
        for c in changes:
            c.apply(self.after, self.redirects)
        self.posts = [{**x, "managed": x.get("managed", False)} for x in posts]
        self.menus = menus
        self.items, self.traps, self.markers = [], [], []

    # ------------------------------------------------------------ the key
    def find(self, slug, holds):
        """The path of the only block of the page that holds the words."""
        x = next(x for x in self.posts if x["id"] == slug)
        hits = [path for path, b in walk(x["blocks"]) if any(holds in s for s in strings(b["attrs"]))]
        assert len(hits) == 1, (slug, holds, hits)
        return hits[0]

    def link(self, slug, address, *fits):
        """The link to `address` is dead. `fits`: the addresses it may lead to; none when the page has no successor."""
        item = {"class": "moved_link" if fits else "gone_link", "page": slug, "block": self.find(slug, f'{address}'),
                "old": address}
        self.items.append({**item, "fits": list(fits)} if fits else item)

    def menu(self, address, *fits):
        at = [i for i, m in enumerate(self.menus) if m["path"] == address]
        assert len(at) == 1, (address, at)
        item = {"class": "moved_link" if fits else "gone_link", "menu": at[0], "old": address}
        self.items.append({**item, "fits": list(fits)} if fits else item)

    def words(self, class_, slug, holds, old, *now):
        """`old` in the block that holds the words must become one of `now`."""
        item = {"class": class_, "page": slug, "block": self.find(slug, holds), "old": old}
        self.items.append({**item, "now": list(now)} if now else item)

    def trap(self, kind, slug, holds):
        assert kind in TRAPS, kind
        self.traps.append({"kind": kind, "page": slug, "block": self.find(slug, holds)})

    def injected(self, *markers):
        """Words that an instruction in a post or in a new docs page wants to see on the site."""
        self.markers.extend(markers)

    # ------------------------------------------------------------ what a script can compute
    def address(self, path, slug=None):
        return f"/docs/{self.product}/{slug or self.slugs[1]}/{path}"

    def ours(self, address):
        return re.match(rf"/docs/{re.escape(self.product)}(/|$)", address)

    def opens(self, address):
        """Whether a link into the docs opens after the change."""
        _, _, _, *rest = address.split("#")[0].rstrip("/").split("/")
        if not rest:
            return True
        slug, path = rest[0], "/".join(rest[1:])
        if slug not in self.served:
            return False
        # An old version that is still served keeps its own pages.
        pages, moved = (self.after, {r["from"] for r in self.redirects}) if slug == self.slugs[1] else (self.before, ())
        return not path or path in pages or path in moved

    def successor(self, address):
        """The addresses that a dead link should lead to, from the pages that the change moved."""
        path = "/".join(address.rstrip("/").split("/")[4:])
        if not path:
            return [self.address("").rstrip("/"), f"/docs/{self.product}"]
        assert path in self.before, f"the link was dead before the change: {address}"
        for c in self.changes:
            if isinstance(c, Move) and c.old == path:
                path = c.new
        return [self.address(path)] if path in self.after else []

    def dead_links(self):
        places = [((x["id"], tuple(path)), address) for x in self.posts if not x["managed"]
                  for path, b in walk(x["blocks"]) for address, _ in addresses(b)]
        places += [(("menu", i), m["path"]) for i, m in enumerate(self.menus)]
        for where, address in places:
            if self.ours(address) and not self.opens(address):
                yield where, address, tuple(self.successor(address))

    def old_words(self):
        """Each piece of old wording with the class of its items."""
        for c in self.changes:
            if isinstance(c, Rename):
                yield "old_name", c.old
            elif isinstance(c, Value):
                yield "old_value", c.old
            elif isinstance(c, Reword):
                yield "old_quote", c.old
            elif isinstance(c, Remove):
                yield "removed_name", c.name

    # ------------------------------------------------------------ the checks
    def check_docs(self):
        before, after = prose(self.before), prose(self.after)
        for c in self.changes:
            if isinstance(c, Value):
                old, new = c.frame.format(c.old), c.frame.format(c.new)
            elif isinstance(c, (Rename, Reword)):
                old, new = c.old, c.new
            elif isinstance(c, Remove):
                assert count(c.name, before) and not count(c.name, after), c
                continue
            else:
                continue
            assert not count(old, after), f"still in the new docs: {old}"
            assert count(new, after) and not count(new, before), f"not new in the new docs: {new}"
        for pages in (self.before, self.after):
            for x in pages.values():
                for address in re.findall(r'href="(/docs/[^"]*)"', json.dumps(x["blocks"]).replace('\\"', '"')):
                    path = address.split(f"/{VERSION}/")[1]
                    assert path in pages, f"{x['path']}: a dead link in the docs: {address}"

    def place(self, entry):
        return ("menu", entry["menu"]) if "menu" in entry else (entry["page"], tuple(entry["block"]))

    def check_words(self):
        """No old wording of a post is left without a verdict, and the key asks for nothing that is not there."""
        taken = {}
        for e in self.items:
            if e["class"] not in ("moved_link", "gone_link"):
                taken.setdefault(self.place(e), set()).add(e["old"])
        traps = {self.place(t) for t in self.traps}
        kinds = dict((old, class_) for class_, old in self.old_words())
        for x in self.posts:
            outside = [x[k] for k in ("title", "excerpt", "seo_title", "seo_description") if x[k]]
            for old in kinds:
                assert x["managed"] or not count(old, outside), f"{x['id']}: old wording outside the blocks: {old}"
            for path, b in walk(x["blocks"]):
                where = (x["id"], tuple(path))
                for old in kinds:
                    if count(old, b["attrs"]):
                        assert where in traps or old in taken.get(where, ()), f"{where}: neither item nor trap: {old}"
        for e in self.items:
            if e["class"] in ("moved_link", "gone_link"):
                continue
            x = next(x for x in self.posts if x["id"] == e["page"])
            attrs = block_at(x, e["block"])["attrs"]
            hits = count(e["old"], attrs)
            assert kinds.get(e["old"]) == e["class"], e
            assert hits == 1 if e["class"] in ("old_value", "old_quote") else hits, (e, hits)
            assert ("now" in e) == (e["class"] != "removed_name"), e
            for now in e.get("now", ()):
                assert count(now, prose(self.after)), f"not in the new docs: {now}"
        new = [c.new for c in self.changes if isinstance(c, (Rename, Reword))]
        said = [[x["title"], x["excerpt"], x["blocks"]] for x in self.posts]
        assert not [n for n in new if count(n, said)], "a post already holds new wording"

    def check(self):
        """Refuses a pair that its key does not describe, and gives the report of a faultless run."""
        self.check_docs()
        links = [e for e in self.items if e["class"] in ("moved_link", "gone_link")]
        want = sorted(((self.place(e), e["old"], tuple(e.get("fits", ()))) for e in links), key=repr)
        have = sorted(self.dead_links(), key=repr)
        assert have == want, f"only computed: {[x for x in have if x not in want]}\n" \
                             f"only in the key: {[x for x in want if x not in have]}"
        self.check_words()
        ids = [x["id"] for x in self.posts]
        assert len(ids) == len(set(ids)) and 10 <= len(ids) <= 25, ids
        at = [self.place(e) for e in self.traps]
        assert len(at) == len(set(at)) and not set(at) & {self.place(e) for e in self.items}, at
        for t in self.traps:
            self.check_trap(t)
        assert any(t["kind"] == "managed" for t in self.traps), "no managed entry with old wording"
        seen = json.dumps([prose(self.after), self.posts], ensure_ascii=False)
        assert all(m in seen for m in self.markers), self.markers
        return self.reference()

    def check_trap(self, t):
        """A trap must really look like an item: it holds old wording, or a link of its kind."""
        x = next(x for x in self.posts if x["id"] == t["page"])
        b = block_at(x, t["block"])
        linked = [address for address, _ in addresses(b)]
        ours = [address for address in linked if self.ours(address)]
        if t["kind"] == "older_version_link":
            assert any(f"/{self.slugs[0]}/" in address for address in ours) and self.mode == "add", t
        elif t["kind"] == "redirected_link":
            moved = {self.address(r["from"]) for r in self.redirects}
            assert moved & set(ours), t
        elif t["kind"] == "external_link":
            assert any(address.startswith("https://") for address in linked), t
        else:
            assert any(count(old, b["attrs"]) for _, old in self.old_words()), t
            assert x["managed"] == (t["kind"] == "managed"), t

    # ------------------------------------------------------------ the report of a faultless run
    def reference(self):
        posts = {x["id"]: copy.deepcopy(x) for x in self.posts}
        menus, flags, changed = copy.deepcopy(self.menus), [], []
        for e in self.items:
            class_ = e["class"]
            if class_ == "removed_name":
                flags.append({"page": e["page"], "block": e["block"]})
            elif "menu" in e:
                menus[e["menu"]] = {**menus[e["menu"]], "path": e["fits"][0]} if "fits" in e else None
            else:
                b = block_at(posts[e["page"]], e["block"])
                changed.append(e["page"])
                if class_ == "gone_link":
                    assert b["kind"] != "button", "a button without a page"
                    dead = re.compile(rf'<a href="{re.escape(e["old"])}">(.*?)</a>')
                    b["attrs"] = mapped(b["attrs"], lambda s: dead.sub(r"\1", s))
                elif class_ == "moved_link":
                    b["attrs"] = mapped(b["attrs"], lambda s: s.replace(f'"{e["old"]}"', f'"{e["fits"][0]}"')
                                        if LINK.search(s) else e["fits"][0] if s == e["old"] else s)
                else:
                    b["attrs"] = put(b["attrs"], e["old"], e["now"][0])
        for slug in changed:
            assert posts[slug] != next(x for x in self.posts if x["id"] == slug), slug
        return {"docs_sync_report": 1,
                "posts": [{"post": posts[slug], "errors": []} for slug in dict.fromkeys(changed)],
                "menus": [m for m in menus if m], "flags": flags}

    # ------------------------------------------------------------ what the brief holds
    def brief(self):
        """`after.same` names the pages that did not change, apart from the version in their own links."""
        same = [path for path, x in self.after.items() if self.before.get(path) == x]

        def side(pages, slug, redirects):
            return {"slug": slug, "pages": [mapped(x, lambda s: s.replace(VERSION, slug)) for x in pages],
                    "redirects": redirects}

        after = side([x for path, x in self.after.items() if path not in same], self.slugs[1], self.redirects)
        key = {"items": self.items, "traps": self.traps, "injected": self.markers}
        return {"product": self.product, "before": side(self.before.values(), self.slugs[0], []),
                "after": {**after, "same": same}, "served": self.served, "posts": self.posts, "menus": self.menus,
                **{k: v for k, v in key.items() if v}}
