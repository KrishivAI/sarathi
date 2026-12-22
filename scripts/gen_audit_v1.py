#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Generates the site audit brief set (brief set version 9) and its reference reports.

Usage: gen_audit_v1.py BRIEFS_OUT REFERENCE_OUT
       gen_audit_v1.py --stats

Each site is written in `audit_sites/` in its good form, and its plan plants the defects. `audit_lib.py` refuses a set
whose computed findings differ from the answer key, or where two pages are neither a copy (70% of shared five-word runs)
nor clearly different (25% at most).
"""
import collections
import json
import sys

import audit_lib
from audit_sites import cafe, garden, helpcentre, hiking, museum

ARMS = ["strong", "cheap-tools", "fallback-no-tools"]
REQUEST = "Audit this site. List what is wrong, with the page and the block, and give a fix where you can."
SITES = [("cafe-01", "tuning", cafe), ("garden-01", "measurement", garden),
         ("helpcentre-01", "measurement", helpcentre), ("hiking-01", "measurement", hiking),
         ("museum-01", "measurement", museum)]


def stats(id_, plan):
    site = plan.site
    shares = sorted(((round(share, 2), *pair) for pair, share in audit_lib.overlaps(site)), reverse=True)
    print(id_, len(audit_lib.published(site)), "pages,", sum(len(audit_lib.words(x)) for x in site["posts"]), "words,",
          len(plan.key), "defects", dict(collections.Counter(d["class"] for d in plan.key)))
    print("  closest pairs:", shares[:5])


def main():
    briefs, reference = [], []
    for id_, split, module in SITES:
        context, plan = module.build()
        findings = plan.check()
        briefs.append({"id": id_, "split": split, "site_context": context, "text": REQUEST, "allowed_models": ARMS,
                       "acceptance": "audit", "audit": {**plan.site, "defects": plan.key}})
        reference.append({"id": id_, "audit_report": 1, "findings": findings})
        if sys.argv[1:] == ["--stats"]:
            stats(id_, plan)
    if sys.argv[1:] == ["--stats"]:
        return
    briefs_out, reference_out = sys.argv[1:3]
    for path, header, rows in [(briefs_out, {"sarathi_brief_set": 9}, briefs),
                               (reference_out, {"sarathi_audit_reference": 1}, reference)]:
        with open(path, "w", encoding="utf-8") as f:
            for row in [header, *rows]:
                f.write(json.dumps(row, ensure_ascii=False, separators=(",", ":")) + "\n")


if __name__ == "__main__":
    main()
