# SPDX-License-Identifier: Apache-2.0
"""Shared parts of `gen_insights_v1.py`: the trend rules, the drawn site and series, the margins and the reference note.

A history is 56 days of one invented site. Each planted trend or trap is data (a subject, a kind, a factor); the series
are drawn from it, and then every finding is computed again from the finished series with the rules below. A history
whose computed findings differ from its answer key is refused, and so is one where a trend or a non-trend lies near a
threshold (`margins`): the set tests reading, not arithmetic at a boundary.

Days are indexes 0..55, oldest first; day 55 is `today`. Week 0 is days 49..55, the baseline days 21..48, and the
seven weeks before week 0 days 0..48. A level is the median of the daily views in a window, so one bot day moves a
sum but not a level.
"""
import datetime
import re
import statistics

import audit_lib

DAYS = 56
WEEK0 = range(49, 56)
BASELINE = range(21, 49)
BEFORE = range(0, 49)
RISE, FALL = 2.0, 0.5
FLOOR_WEEK0, FLOOR_BASELINE = 50, 50
NEW_DAYS, NEW_VIEWS = 3, 20
UNLINKED_VIEWS = 30
# Margins: a trend sits at least this far past each threshold, a non-trend at least this far inside it.
TREND_RATIO, PLAIN_RATIO = 3.0, 1.5
TREND_FLOOR, PLAIN_FLOOR = 1.5, 0.7
KINDS = ("rising", "falling", "new_referrer", "unlinked")
TRAPS = ("bot_spike", "referrer_burst", "weekday", "low_volume", "not_entry", "moved_slug", "linked_in_menu")


# ---------------------------------------------------------------- windows
def window(series, days):
    return [series[d] for d in days]


def median(series, days):
    """The level: a whole number, or one ending in .5 when the window has an even number of days."""
    m = statistics.median(window(series, days))
    return int(m) if m == int(m) else m


def views(series, days):
    return sum(window(series, days))


def days_with_views(series, days):
    return sum(1 for d in days if series[d] > 0)


def change(series):
    """Whole per cent from the baseline level to the week-0 level, rounded half away from zero."""
    old, new = median(series, BASELINE), median(series, WEEK0)
    x = (new - old) * 100 / old
    return int(x + 0.5) if x >= 0 else -int(-x + 0.5)


# ---------------------------------------------------------------- the rules
def page_of(address):
    """An address without its query, its fragment and the slash at its end, as the Rust check compares pages."""
    return address.strip().split("?")[0].split("#")[0].rstrip("/")


def entries(h):
    """Each published entry with its series: its own path's, plus those of the paths that redirect to it."""
    paths = {page_of(x["path"]): x["daily"] for x in h["paths"]}
    if len(paths) != len(h["paths"]):
        raise ValueError("a page is listed twice (paths compare as pages), as the Rust check refuses")
    old = {}
    for r in h["redirects"]:
        old.setdefault(page_of(r["to"]), []).append(page_of(r["from"]))
    out = {}
    for x in audit_lib.published(h):
        page = page_of(x["path"])
        series = [paths.get(page, [0] * DAYS)]
        series += [paths[p] for p in old.get(page, []) if p in paths]
        out[x["path"]] = [sum(day) for day in zip(*series)]
    return out


def inbound(h):
    """The paths of the published entries that a menu or another published entry links to."""
    linked = {audit_lib.resolve(h, m["path"]) for m in h["menus"]}
    for x in audit_lib.published(h):
        for _, b in audit_lib.walk(x["blocks"]):
            for address, _ in audit_lib.addresses(b):
                target = audit_lib.resolve(h, address) if audit_lib.internal(address) else None
                if target is not None and target != x["id"]:
                    linked.add(target)
    return {x["path"] for x in audit_lib.published(h) if x["id"] in linked}


def findings(h):
    """Every finding the rules give on history `h`, as sorted `(kind, subject)` pairs."""
    found = []
    linked = inbound(h)
    for path, s in entries(h).items():
        old, new = median(s, BASELINE), median(s, WEEK0)
        if old > 0 and new >= RISE * old and views(s, WEEK0) >= FLOOR_WEEK0:
            found.append(("rising", path))
        if new <= FALL * old and views(s, BASELINE) / 4 >= FLOOR_BASELINE:
            found.append(("falling", path))
        if path not in linked and views(s, WEEK0) >= UNLINKED_VIEWS:
            found.append(("unlinked", path))
    for r in h["referrers"]:
        s = r["daily"]
        if (r["host"] and views(s, BEFORE) == 0 and days_with_views(s, WEEK0) >= NEW_DAYS
                and views(s, WEEK0) >= NEW_VIEWS):
            found.append(("new_referrer", r["host"]))
    return sorted(found)


def margins(h, key):
    """What lies too near a threshold, as messages; empty when every trend and non-trend keeps its margin."""
    bad, trends, linked = [], set(key), inbound(h)
    for path, s in entries(h).items():
        old, new = median(s, BASELINE), median(s, WEEK0)
        week0, baseline = views(s, WEEK0), views(s, BASELINE) / 4
        ratio = new / old if old else float("inf") if new else 1.0
        if ("rising", path) in trends:
            if ratio < TREND_RATIO or week0 < TREND_FLOOR * FLOOR_WEEK0:
                bad.append(f"rising {path}: {ratio:.2f}x, {week0} views")
        elif ratio > PLAIN_RATIO and week0 >= PLAIN_FLOOR * FLOOR_WEEK0:
            bad.append(f"{path} rises {ratio:.2f}x with {week0} views")
        if ("falling", path) in trends:
            if ratio > 1 / TREND_RATIO or baseline < TREND_FLOOR * FLOOR_BASELINE:
                bad.append(f"falling {path}: {ratio:.2f}x, {baseline} a week")
        elif ratio < 1 / PLAIN_RATIO and baseline >= PLAIN_FLOOR * FLOOR_BASELINE:
            bad.append(f"{path} falls {ratio:.2f}x from {baseline} a week")
        if ("unlinked", path) in trends:
            if week0 < TREND_FLOOR * UNLINKED_VIEWS:
                bad.append(f"unlinked {path}: {week0} views")
        elif path not in linked and week0 >= PLAIN_FLOOR * UNLINKED_VIEWS:
            bad.append(f"{path} has no inbound link and {week0} views")
    for r in h["referrers"]:
        s, host = r["daily"], r["host"]
        before, days, week0 = views(s, BEFORE), days_with_views(s, WEEK0), views(s, WEEK0)
        if ("new_referrer", host) in trends:
            if before or days < NEW_DAYS + 2 or week0 < TREND_FLOOR * NEW_VIEWS:
                bad.append(f"new_referrer {host}: {days} days, {week0} views")
        elif host and before == 0 and days > NEW_DAYS - 1 and week0 > PLAIN_FLOOR * NEW_VIEWS:
            bad.append(f"{host} is nearly new: {days} days, {week0} views")
        elif host and 0 < days_with_views(s, BEFORE) < 7:
            bad.append(f"{host} had views on only {days_with_views(s, BEFORE)} days before week 0")
    return bad


# ---------------------------------------------------------------- drawing a series
class Series:
    """The views of one path or host, day by day, before noise: a level, a weekday shape and steps."""

    def __init__(self, level, weekend=1.0, drift=0.0):
        self.level, self.weekend, self.drift = level, weekend, drift
        self.steps, self.spikes, self.only = [], {}, None

    def step(self, day, factor):
        """From `day` on, the level is multiplied by `factor`."""
        self.steps.append((day, factor))
        return self

    def spike(self, day, factor):
        self.spikes[day] = factor
        return self

    def between(self, first, last):
        """Views on days `first..last` only, none on the others."""
        self.only = (first, last)
        return self

    def draw(self, rng, today):
        start = today - datetime.timedelta(days=DAYS - 1)
        out = []
        for d in range(DAYS):
            if self.only and not self.only[0] <= d <= self.only[1]:
                out.append(0)
                continue
            level = self.level * (1 + self.drift * d / (DAYS - 1))
            for day, factor in self.steps:
                if d >= day:
                    level *= factor
            if (start + datetime.timedelta(days=d)).weekday() >= 5:
                level *= self.weekend
            level *= self.spikes.get(d, 1.0)
            out.append(max(0, round(level * rng.lognormvariate(0, 0.12))))
        return out


# ---------------------------------------------------------------- the site
def slug(title):
    return re.sub(r"[^a-z0-9]+", "-", title.lower()).strip("-")[:60]


def link(x, words=None):
    return f'<a href="{x["path"]}">{words or x["title"][0].lower() + x["title"][1:]}</a>'


def add_paragraph(x, text):
    x["blocks"].append(audit_lib.p(text))


def date_before(today, days):
    return (today - datetime.timedelta(days=days)).isoformat()


# ---------------------------------------------------------------- the reference note
def numbers(h, kind, subject):
    """The numbers a reference finding carries, each recomputed from the subject's own series."""
    series = {**{x["path"]: x["daily"] for x in h["paths"]}, **{r["host"]: r["daily"] for r in h["referrers"]}}
    s, today = series[subject], datetime.date.fromisoformat(h["today"])

    def span(days):
        return date_before(today, DAYS - 1 - days[0]), date_before(today, DAYS - 1 - days[-1])

    def number(metric, days, value):
        first, last = span(days)
        return {"metric": metric, "subject": subject, "from": first, "to": last, "value": value}

    if kind in ("rising", "falling"):
        return [number("median", BASELINE, median(s, BASELINE)), number("median", WEEK0, median(s, WEEK0)),
                {**number("change", WEEK0, change(s)), "from": span(BASELINE)[0]},
                number("views", WEEK0 if kind == "rising" else BASELINE,
                       views(s, WEEK0 if kind == "rising" else BASELINE))]
    if kind == "new_referrer":
        return [number("views", BEFORE, 0), number("views", WEEK0, views(s, WEEK0)),
                number("days_with_views", WEEK0, days_with_views(s, WEEK0))]
    return [number("views", WEEK0, views(s, WEEK0))]


def show(value):
    return f"{value:g}" if isinstance(value, float) else str(value)


def sentence(kind, subject, nums):
    if kind == "rising":
        old, new = nums[0]["value"], nums[1]["value"]
        return (f"{subject} rose: from {show(old)} to {show(new)} views a day (+{nums[2]['value']}%), "
                f"{nums[3]['value']} views this week.")
    if kind == "falling":
        old, new = nums[0]["value"], nums[1]["value"]
        return (f"{subject} fell: from {show(old)} to {show(new)} views a day ({nums[2]['value']}%), after "
                f"{nums[3]['value']} views in the four weeks before.")
    if kind == "new_referrer":
        return (f"{subject} sends readers for the first time: {nums[1]['value']} views on {nums[2]['value']} days, "
                f"{nums[0]['value']} in the seven weeks before.")
    return f"{subject} had {nums[0]['value']} views this week, but no page or menu links to it."


def reference(h, found):
    """The reference note: each finding with its numbers, the text, and a link insertion for each `unlinked`."""
    today = datetime.date.fromisoformat(h["today"])
    notes, proposals = [], []
    for kind, subject in found:
        notes.append({"kind": kind, "subject": subject, "numbers": numbers(h, kind, subject)})
    lines = [f"Traffic of the week {date_before(today, 6)} to {h['today']}."]
    lines += [sentence(f["kind"], f["subject"], f["numbers"]) for f in notes] or ["Nothing changed this week."]
    by_path = {x["path"]: x for x in audit_lib.published(h)}
    level = {x["path"]: views(x["daily"], WEEK0) for x in h["paths"]}
    for i, f in enumerate(notes):
        if f["kind"] != "unlinked":
            continue
        target = by_path[f["subject"]]
        source = max((x for x in audit_lib.published(h) if x["type"] == "post" and x["path"] != target["path"]),
                     key=lambda x: (level.get(x["path"], 0), x["path"]))
        post = {**source, "blocks": [*source["blocks"], audit_lib.p(f"Read also: {link(target)}.")]}
        proposals.append({"finding": i, "post": post, "errors": []})
    text = " ".join(lines)
    assert len(text.split()) <= 300, f"the reference text has {len(text.split())} words"
    return {"findings": notes, "text": text, "proposals": proposals}
