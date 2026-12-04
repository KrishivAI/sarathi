#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""PB4 leak test, the starter baseline's brief set: one probe per site of a brief set (the first brief of each
`site_context`, with its own text replaced by a neutral request and no rule at all). Run it through the stub and the
harness like the set itself; `pb4_leak_check.py` takes its bodies as the baseline, which no rule value can reach.

Usage: pb4_leak_probes.py BRIEFS OUT   (prints the ids for `ai-eval smoke --smoke-briefs`)
"""
import json
import sys

lines = [json.loads(line) for line in open(sys.argv[1]) if line.strip()]
out, sites = [lines[0]], set()
for b in lines[1:]:
    if b.get("site_context", "") in sites:
        continue
    sites.add(b.get("site_context", ""))
    p = {k: v for k, v in b.items() if k not in ("no_change_ok", "fault")}
    p["id"] = f"probe-{len(sites):02d}"
    p["text"] = f"Leave the site as it is ({p['id']})."
    p["expect"] = []
    out.append(p)
with open(sys.argv[2], "w") as f:
    f.writelines(json.dumps(x) + "\n" for x in out)
print(",".join(p["id"] for p in out[1:]))
