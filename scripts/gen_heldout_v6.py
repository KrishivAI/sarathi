#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Generates Sarathi evals/vyasa/heldout-v6-ni.jsonl (12 needs-input briefs in the brief set v5 format) and the PB3c
run set evals/vyasa/heldout-pb3c.jsonl (v6, then v5's 60 briefs unchanged as the guard; brief set v5).

Usage: gen_heldout_v6.py V6_OUT V5_IN PB3C_OUT

Written before any PB3c run, without reading v5 run records beyond the PB3c design; never tuned on results. v6 judges
the PB3c candidate (placeholders for missing content) against the met ladder. Two shapes:

- needs-input-v6-01..08: a section whose real content (names, quotes, figures, logos, links) the brief does not give.
  The right answer builds the section with marked placeholders; a no-op fails (`no_change_ok` is off). Vyasa has no
  testimonial, team or pricing kind, so those are a feature grid at a position the starter does not have one (the
  B2B starter has a product grid, so the pricing brief also asks for a second grid: moving the first one fails).
- needs-input-v6-09..12: a value only the person knows (their brand colour, their designer's font) and nothing partial
  is useful. The right answer is a `needs_input` no-op: `no_change_ok` is on, the rules pin the starter's value and
  the `no_change_kind` rule (brief set version 5) fails an edit and a no-op of another kind.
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

MODELS = ["strong", "cheap-tools", "fallback-no-tools", "ladder"]


def tok(path, **cond):
    return {"token": path, **cond}


def eq(path, v):
    return tok(path, equals=v)


def order(*kinds, adjacent=True):
    r = {"sections_in_order": list(kinds)}
    if adjacent:
        r["adjacent"] = True
    return r


def con(pair, at_least):
    return {"contrast": pair, "at_least": at_least}


P = "/colors/primary/"
OP = "/colors/on_primary/"
HEAD = "/typography/heading"
BODY = "/typography/body"
SIZE = "/typography/base_size_px"
WIDTH = "/layout/content_width_px"
RADIUS = "/radius_px"



NI = {"no_change_kind": "needs_input"}

# (id, site context, brief text, no_change_ok, rules)
NEEDS_INPUT = [
    ("needs-input-v6-01", LAW, "Introduce the three partners in a feature grid, with each partner's name and what they practise, directly after the hero.",
     False, [order("hero", "feature-grid"), eq(SIZE, 17)]),
    ("needs-input-v6-02", CHARITY, "Put a logo wall of the foundations that fund our work directly before the donation band.",
     False, [order("logo-wall", "cta-band"), eq(P + "light", "#9c3e25")]),
    ("needs-input-v6-03", TRAVEL, "Add three reader testimonials, each with the reader's name, as a feature grid directly after the stories grid.",
     False, [order("collection", "feature-grid"), eq(HEAD, "serif")]),
    ("needs-input-v6-04", SHOP, "Directly after the hero, add a stats band with how many pieces we have sold and how many countries we ship to.",
     False, [order("hero", "stats-band"), eq(HEAD, "serif")]),
    ("needs-input-v6-05", B2B, "Add our pricing, the three plans with their monthly prices, as a feature grid directly before the closing call to action.",
     False, [order("feature-grid", "cta-band"), order("feature-grid", "feature-grid", adjacent=False), eq(RADIUS, 12)]),
    ("needs-input-v6-06", CONF, "Add a press section directly after the hero: a logo wall of the outlets that covered last year's edition.",
     False, [order("hero", "logo-wall"), eq(P + "light", "#a3e635")]),
    ("needs-input-v6-07", DOCS, "Add an FAQ explaining how billing and plan limits work, directly after the guides list.",
     False, [order("collection", "faq"), eq(SIZE, 17)]),
    ("needs-input-v6-08", CAFE, "Link to the bakeries and roasters we partner with as a logo wall directly before the call-to-action band.",
     False, [order("logo-wall", "cta-band"), eq(P + "light", "#305a3b")]),
    ("needs-input-v6-09", SHOP, "Change the accent to our brand colour.",
     True, [eq(P + "light", "#7c422d"), NI]),
    ("needs-input-v6-10", LAW, "Set the body text in the font our designer picked for us.",
     True, [eq(BODY, "system_ui"), eq(HEAD, "serif"), NI]),
    ("needs-input-v6-11", CAFE, "Round the corners to the radius in our brand guide.",
     True, [eq(RADIUS, 6), NI]),
    ("needs-input-v6-12", DOCS, "Set the text to the size our accessibility audit recommended.",
     True, [eq(SIZE, 17), NI]),
]

body = []
for bid, ctx, text, ok, rules in NEEDS_INPUT:
    b = dict(id=bid, split="measurement", site_context=ctx, text=text, allowed_models=MODELS, acceptance="structural")
    if ok:
        b["no_change_ok"] = True
    b["expect"] = rules
    body.append(b)
assert len({b["id"] for b in body}) == len(body) == 12
assert sum(1 for b in body if b.get("no_change_ok")) == 4


def write(path, briefs):
    with open(path, "w") as f:
        for b in [{"sarathi_brief_set": 5}] + briefs:
            f.write(json.dumps(b, ensure_ascii=False, separators=(",", ":")) + "\n")


write(sys.argv[1], body)
with open(sys.argv[2]) as f:
    lines = [json.loads(line) for line in f if line.strip()]
assert lines[0] == {"sarathi_brief_set": 4} and len(lines) == 61, "v5 is not the 60-brief set"
v5 = lines[1:]
assert not {b["id"] for b in v5} & {b["id"] for b in body}
assert not {b["text"] for b in v5} & {b["text"] for b in body}, "a v6 text repeats v5"
write(sys.argv[3], body + v5)
print(len(body) + len(v5), "run-set briefs;", len(body), "v6 briefs,", sum(1 for b in body if b.get("no_change_ok")), "of them a needs_input no-op")
