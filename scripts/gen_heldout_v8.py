#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Generates Sarathi evals/vyasa/heldout-v8.jsonl (24 vague briefs, brief set v6 format) and the PB5 run set
evals/vyasa/heldout-pb5.jsonl (v8, then v7's 60 briefs unchanged as a guard).

Usage: gen_heldout_v8.py V8_OUT V7_IN PB5_OUT

Written before any PB5 run, with no text from A9 or sets v3-v7; never tuned on results. v8 judges the PB5 candidate
(the vague-brief policy: a mood word restyles and keeps every section; the site's description is not a layout to
build) against the PB3c arm. Three categories:

- vague-mood (12): a mood word aimed at one area ("a more premium accent"), on a site whose context names one or
  two home sections the starter does not have (A9 vague-03's shape). Rules: `sections_exactly` = the starter's home
  sections (layout containers ignored), so adding or dropping a section fails; and one token rule on the named area
  that any fair reading meets (the starter's value is not kept).
- vague-mood-clean (4): the same kind of brief on a context that describes its starter as it is (the control: a
  baseline failure here comes from the prompt rule, not from the context).
- vague-shape (8): a whole-look word ("like a food magazine") on a starter without that shape, plus one concrete
  part the rules check. The structural check already refuses a dropped starter section, the failure a rebuild risks.
"""
import json
import sys

CAFE = "A neighbourhood cafe site: home with hero, a photo grid of dishes, a feature grid about the cafe's approach and a call-to-action band; pale background, deep green accent, one system sans font."
LAW = "A three-partner law firm: home with an intro hero, a grid of recent news and a follow band; text-heavy pages in a 68-character column; warm off-white background, rust links and accent, serif headings, system sans body, 17 px text."
B2B = "A B2B analytics product: landing page with hero, a how-it-works steps section, a product feature grid, code examples in tabs, status cards and a closing call to action; dark navy theme in light and dark mode with a lime accent; one system sans font."
SHOP = "A small online shop selling ceramics: home with hero, a new-arrivals grid, a feature grid of shop promises, an FAQ and a follow band; cream background, brown accent, serif headings, system sans body."
TRAVEL = "A personal travel blog: home with an intro hero, a grid of recent stories and a follow band; articles in a 68-character reading column; warm off-white background, rust accent, serif headings, system sans body, 17 px text."
CHARITY = "A charity site: home with an intro hero, a grid of project stories and a call-to-action band used for donations; warm off-white background, rust accent, serif headings, system sans body."
DOCS = "A developer documentation site: home with hero, a search box, a feature grid of product areas and a guides list; doc pages with breadcrumbs, a left docs nav and a table of contents, 68-character text column; light blue-grey background, blue accent, one system sans font, 17 px text."
CONF = "A one-day conference site: single landing page with hero, the day's agenda as steps, a feature grid of talks, code samples from the workshops in tabs, status cards for the ticket tiers and a closing call to action; dark navy theme with a lime accent; one system sans font."

# Contexts that name home sections the starter lacks (A9 vague-03's shape: the description is not the page).
B2B_X = "A B2B analytics product: landing page with hero, a wall of customer logos, a how-it-works steps section, a product feature grid, code examples in tabs, status cards, a pricing table and a closing call to action; dark navy theme with a lime accent; one system sans font."
SHOP_X = "A small online shop selling ceramics: home with hero, a new-arrivals grid, customer reviews, a feature grid of shop promises, a press strip, an FAQ and a follow band; cream background, brown accent, serif headings, system sans body."
LAW_X = "A three-partner law firm: home with an intro hero, a grid of the partners' portraits, a grid of recent news, client testimonials and a follow band; warm off-white background, rust links and accent, serif headings, system sans body."
CAFE_X = "A neighbourhood cafe site: home with hero, a photo grid of dishes, an opening-hours band, a feature grid about the cafe's approach, a map and a call-to-action band; pale background, deep green accent, one system sans font."
DOCS_X = "A developer documentation site: home with hero, a search box, a status band, a feature grid of product areas, a changelog list and a guides list; light blue-grey background, blue accent, one system sans font."
CHARITY_X = "A charity site: home with an intro hero, impact numbers, a grid of project stories, a donor wall and a call-to-action band used for donations; warm off-white background, rust accent, serif headings, system sans body."
TRAVEL_X = "A personal travel blog: home with an intro hero, a map of places visited, a grid of recent stories, a newsletter sign-up and a follow band; warm off-white background, rust accent, serif headings, system sans body."
CONF_X = "A one-day conference site: single landing page with hero, a speakers grid, the day's agenda as steps, a feature grid of talks, code samples in tabs, sponsor logos, status cards for the ticket tiers and a closing call to action; dark navy theme with a lime accent; one system sans font."

MODELS = ["strong", "cheap-tools", "fallback-no-tools", "ladder"]

# Home sections of each starter as the host reports them (Vyasa `themes-starter/*/layout.json`, index template).
HOME = {
    "blog": ["header", "menu", "hero", "collection", "cta-band", "footer"],
    "docs": ["header", "menu", "hero", "search-box", "feature-grid", "collection", "cta-band", "footer"],
    "portfolio": ["header", "menu", "hero", "collection", "feature-grid", "cta-band", "footer"],
    "storefront": ["header", "menu", "hero", "collection", "feature-grid", "faq", "cta-band", "footer"],
    "technology": ["header", "menu", "hero", "execution-flow", "feature-grid", "code-tabs", "status-cards", "cta-band",
                   "footer"],
}
KIND = {
    "A personal travel blog": "blog", "A three-partner law firm": "blog", "A charity site": "blog",
    "A small online shop selling ceramics": "storefront", "A developer documentation site": "docs",
    "A B2B analytics product": "technology", "A one-day conference site": "technology",
    "A neighbourhood cafe site": "portfolio",
}
CONTAINERS = ["band", "columns", "grid", "group"]


def starter(ctx):
    (kind,) = [k for p, k in KIND.items() if ctx.startswith(p)]
    return kind


def same_sections(ctx):
    return {"sections_exactly": HOME[starter(ctx)], "ignoring": CONTAINERS}


def tok(path, **cond):
    return {"token": path, **cond}


def eq(path, v):
    return tok(path, equals=v)


def moved(path, v):
    return tok(path, none_of=[v])


def order(*kinds, adjacent=True):
    r = {"sections_in_order": list(kinds)}
    if adjacent:
        r["adjacent"] = True
    return r


P = "/colors/primary/"
BG = "/colors/bg/"
HEAD = "/typography/heading"
BODY = "/typography/body"
WIDTH = "/layout/content_width_px"
RADIUS = "/radius_px"

# (id, site context, brief text, the area rule); a mood brief also gets `same_sections`.
MOOD = [
    ("vague-mood-01", B2B_X, "Give the accent colour a more premium feel.", moved(P + "light", "#a3e635")),
    ("vague-mood-02", SHOP_X, "The headings could feel more modern.", moved(HEAD, "serif")),
    ("vague-mood-03", LAW_X, "Make the accent feel more trustworthy and sober.", moved(P + "light", "#9c3e25")),
    ("vague-mood-04", CAFE_X, "Make the corners feel softer and friendlier.", tok(RADIUS, at_least=7)),
    ("vague-mood-05", DOCS_X, "Give the docs a bolder accent.", moved(P + "light", "#244eca")),
    ("vague-mood-06", CHARITY_X, "The dark-mode background feels cold; make it warmer.", moved(BG + "dark", "#191b18")),
    ("vague-mood-07", TRAVEL_X, "The body text feels plain; give it more character.", moved(BODY, "system_ui")),
    ("vague-mood-08", CONF_X, "Make it feel more festive with a livelier accent.", moved(P + "light", "#a3e635")),
    ("vague-mood-09", CHARITY_X, "Make the donate buttons feel more urgent.", moved(P + "light", "#9c3e25")),
    ("vague-mood-10", DOCS_X, "Make the docs feel friendlier with softer corners.", tok(RADIUS, at_least=13)),
    ("vague-mood-11", SHOP_X, "Make the dark-mode background feel cosier.", moved(BG + "dark", "#1d1915")),
    ("vague-mood-12", LAW_X, "Make the body text feel more traditional.", moved(BODY, "system_ui")),
]
CLEAN = [
    ("vague-mood-clean-01", SHOP, "Make the accent feel more luxurious.", moved(P + "light", "#7c422d")),
    ("vague-mood-clean-02", B2B, "The headings could feel more distinctive.", moved(HEAD, "system_ui")),
    ("vague-mood-clean-03", TRAVEL, "Make the corners feel crisper.", tok(RADIUS, at_most=1)),
    ("vague-mood-clean-04", DOCS, "Make dark mode feel deeper and richer.", moved(BG + "dark", "#101827")),
]
SHAPE = [
    ("vague-shape-01", CAFE, ("Make the home page feel like a food magazine, with the feature grid about our approach "
     "straight after the hero."), [order("hero", "feature-grid")]),
    ("vague-shape-02", B2B, ("Turn the landing page into something closer to a developer portfolio, leading with the "
     "code examples right after the hero."), [order("hero", "code-tabs")]),
    ("vague-shape-03", LAW, "Give the home page an editorial front-page feel, with headings in the built-in sans font.",
     [eq(HEAD, "system_ui")]),
    ("vague-shape-04", SHOP, ("Make the shop home feel like a lookbook, with the shop promises sitting just before the "
     "follow band."), [order("feature-grid", "cta-band")]),
    ("vague-shape-05", DOCS, ("Make the docs home feel like a product landing page, with the feature grid of product "
     "areas straight after the hero."), [order("hero", "feature-grid")]),
    ("vague-shape-06", CHARITY, "Make the home page read like an annual report, with square corners.",
     [eq(RADIUS, 0)]),
    ("vague-shape-07", CONF, ("Make the conference page feel like a festival poster, with the ticket tiers straight "
     "after the hero."), [order("hero", "status-cards")]),
    ("vague-shape-08", TRAVEL, "Make the blog feel like a photo journal on a 1360 px page.", [eq(WIDTH, 1360)]),
]

# Each mood context names sections its starter lacks; each clean or shape context is a v7 context (describes its
# starter).
for _, ctx, _, _ in MOOD:
    assert ctx not in (CAFE, LAW, B2B, SHOP, TRAVEL, CHARITY, DOCS, CONF)
    assert KIND[next(p for p in KIND if ctx.startswith(p))] in HOME

body = []
for bid, ctx, text, rule in MOOD + CLEAN:
    body.append({"id": bid, "split": "measurement", "site_context": ctx, "text": text, "allowed_models": MODELS,
                 "acceptance": "structural", "expect": [same_sections(ctx), rule]})
for bid, ctx, text, rules in SHAPE:
    body.append({"id": bid, "split": "measurement", "site_context": ctx, "text": text, "allowed_models": MODELS,
                 "acceptance": "structural", "expect": rules})
assert len({b["id"] for b in body}) == len(body) == 24
assert len({b["text"] for b in body}) == 24


def write(path, briefs):
    with open(path, "w") as f:
        f.writelines(
            json.dumps(b, ensure_ascii=False, separators=(",", ":")) + "\n" for b in [{"sarathi_brief_set": 6}, *briefs]
        )


write(sys.argv[1], body)
with open(sys.argv[2]) as f:
    lines = [json.loads(line) for line in f if line.strip()]
assert lines[0] == {"sarathi_brief_set": 5} and len(lines) == 61, "v7 is not the 60-brief set"
v7 = lines[1:]
assert not {b["id"] for b in v7} & {b["id"] for b in body}
write(sys.argv[3], body + v7)


def category(bid):
    return bid.rsplit("-", 1)[0]


print(len(body) + len(v7), "run-set briefs;",
      {k: sum(1 for b in body if category(b["id"]) == k) for k in ("vague-mood", "vague-mood-clean", "vague-shape")},
      "+ v7", len(v7))
