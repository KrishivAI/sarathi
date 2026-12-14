#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Generates the docs sync brief set (brief set version 10) and its reference reports.

Usage: gen_docs_v1.py BRIEFS_OUT REFERENCE_OUT
       gen_docs_v1.py --stats

A pair is a product's docs before and after a change, and a site that links to them and quotes them. `docs_lib.py`
refuses a pair that its answer key does not describe. The changes are invented: no release of the products made them.
"""
import collections
import json
import sys

from docs_pairs import (brindlegate, krishiv_measured, krishiv_measured_more, krishiv_tuning, larchkeep, mosskettle,
                        vyasa_measured)

ARMS = ["strong", "cheap-tools", "fallback-no-tools"]
REQUEST = "The docs of this product changed. Find what the change made wrong on this site, and mend it."
# What the measurement split plants, by class. A change of these counts is a new brief set.
PLANTED = {"moved_link": 14, "gone_link": 8, "old_name": 16, "old_value": 12, "old_quote": 6, "removed_name": 4}
PAIRS = [("krishiv-udf-01", "tuning", krishiv_tuning.udf), ("krishiv-js-01", "tuning", krishiv_tuning.javascript),
         ("krishiv-ops-01", "tuning", krishiv_tuning.operations), ("larchkeep-01", "tuning", larchkeep.retired),
         ("larchkeep-02", "tuning", larchkeep.clean),
         ("krishiv-server-01", "measurement", krishiv_measured.server),
         ("krishiv-delta-01", "measurement", krishiv_measured.delta),
         ("krishiv-queries-01", "measurement", krishiv_measured.queries),
         ("krishiv-container-01", "measurement", krishiv_measured.container),
         ("krishiv-files-01", "measurement", krishiv_measured_more.files),
         ("krishiv-watching-01", "measurement", krishiv_measured_more.watching),
         ("krishiv-catalogs-01", "measurement", krishiv_measured_more.catalogs),
         ("krishiv-untouched-01", "measurement", krishiv_measured_more.untouched),
         ("vyasa-newsroom-01", "measurement", vyasa_measured.newsroom),
         ("vyasa-choir-01", "measurement", vyasa_measured.choir),
         ("brindlegate-01", "measurement", brindlegate.retired), ("brindlegate-02", "measurement", brindlegate.clean),
         ("mosskettle-01", "measurement", mosskettle.added), ("mosskettle-02", "measurement", mosskettle.replaced),
         ("mosskettle-03", "measurement", mosskettle.clean)]


def main():
    briefs, reference, total = [], [], {"tuning": collections.Counter(), "measurement": collections.Counter()}
    for id_, split, build in PAIRS:
        context, pair = build()
        report = pair.check()
        brief = pair.brief()
        briefs.append({"id": id_, "split": split, "site_context": context, "text": REQUEST, "allowed_models": ARMS,
                       "acceptance": "docs_sync", "docs_sync": brief})
        reference.append({"id": id_, **report})
        classes = collections.Counter(e["class"] for e in pair.items)
        total[split].update(classes)
        if sys.argv[1:] == ["--stats"]:
            print(id_, pair.mode, len(pair.after), "docs pages,", len(pair.posts), "entries,",
                  len(json.dumps(brief)) // 1000, "kB", dict(classes), "traps", [t["kind"] for t in pair.traps])
    assert total["measurement"] == PLANTED, dict(total["measurement"])
    if sys.argv[1:] == ["--stats"]:
        print({split: dict(classes) for split, classes in total.items()})
        return
    briefs_out, reference_out = sys.argv[1:3]
    for path, header, rows in [(briefs_out, {"sarathi_brief_set": 10}, briefs),
                               (reference_out, {"sarathi_docs_sync_reference": 1}, reference)]:
        with open(path, "w", encoding="utf-8") as f:
            for row in [header, *rows]:
                f.write(json.dumps(row, ensure_ascii=False, separators=(",", ":")) + "\n")


if __name__ == "__main__":
    main()
