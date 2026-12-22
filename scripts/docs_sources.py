# SPDX-License-Identifier: Apache-2.0
"""Writes `evals/vyasa/docs-sync/sources/*.jsonl`: docs pages of Krishiv and Vyasa as block documents.

    python3 scripts/docs_sources.py <krishiv-engine checkout> <vyasa checkout>

Run once per pinned commit; the result is committed. `gen_docs_v1.py` reads only the result, so the brief set does not
depend on another repository. The pages are read with `git show` at the pinned commit, whatever the checkout has.

The reader knows the Markdown that the chosen pages use and refuses everything else, so no text is lost in silence. A
long page is cut after a whole section, and the row says how many sections are left out. A link to a page that is not in
the sources, or to a file of the repository, keeps its words and loses its address.
"""
import html
import json
import pathlib
import posixpath
import re
import subprocess
import sys

OUT = pathlib.Path(__file__).parent.parent / "evals/vyasa/docs-sync/sources"
# A page keeps whole sections up to this many characters of Markdown, and always its first one.
BUDGET = 5000
# Not taken: `reference/result-cache`, where a broken code span leaves open what the sentence says.
KRISHIV = {
    "commit": "4339f2288db450e34987610b39cd2317c3eb7041",
    "measurement": """
        get-started/install get-started/quickstart concepts/compatibility concepts/stability
        connectors/cdc connectors/delta connectors/hive-metastore connectors/iceberg-rest-catalog connectors/iceberg
        connectors/kafka connectors/object-stores connectors/unity-catalog
        guides/access-control guides/asof-join guides/check-compat guides/collations-and-icu guides/data-sources
        guides/delta-dml guides/deploy guides/embedded-connect guides/flight-sql guides/krishiv-doctor
        guides/lakehouse-tables guides/local-lakehouse-docker-compose guides/metric-views guides/query-events
        guides/resource-groups guides/run-krishiv-in-docker guides/run-sql-from-the-command-line
        guides/single-node-server-security guides/time-types guides/upgrading-from-0.2 guides/vector-search
        io/avro io/csv io/json io/parquet io/text
        reference/admin-api reference/config/index reference/events reference/explain-analyze reference/metrics-v1
        reference/system-tables""".split(),
    "tuning": """
        connectors/python-data-sources get-started/javascript guides/javascript-streaming-and-sessions
        guides/migrating-jvm-udfs guides/notebooks-and-datasets guides/observability guides/pyspark-migration
        guides/pyspark-tests-in-ci guides/python-data-sources guides/python-table-functions guides/python-udf-profiler
        guides/python-udf-sandbox guides/python-udf-tenants guides/tokio-console reference/javascript/index""".split(),
}
VYASA = {
    "commit": "bb3681edbae1bef808beee2914110c0815ae8da6",
    "measurement": """
        AI-MODELS ARCHITECTURE BLOCKS DEPLOYMENT DOCS-BUNDLES FEATURE-MATRIX FORMS IMPORT MARKETPLACE MCP OPERATIONS
        PERFORMANCE PUBLISHING RELEASE-CHECKLIST ROUTE-ACCESS SECURITY TECH-STACK THEMES VERSIONING plugin-api""".split(),
    "tuning": [],
}
# The configuration reference is one table of 119 KB. The rows of these groups are kept, and these columns.
CONFIG = ("krishiv.advisor.", "krishiv.memory.", "krishiv.server.", "krishiv.resultCache.", "krishiv.queryLog.")
CONFIG_COLUMNS = ("Key", "Type", "Default", "Description")

FENCE = re.compile(r"^(\s*)```([\w-]*)\s*$")
ITEM = re.compile(r"^(\s*)([-*+]|\d+\.) +(.*)$")
HEADING = re.compile(r"^(#{1,6}) +(.+?)\s*$")
RULE = re.compile(r"^\s*\|?[\s:|-]+\|[\s:|-]*$")
COMMENT = re.compile(r"<!--.*?-->", re.S)
TOKEN = re.compile(r"(?P<tick>`+)(?P<code>.+?)(?P=tick)(?!`)|\[(?P<words>(?:`[^`]*`|[^\[\]`])+)\]\((?P<to>[^()\s]+)\)"
                   r"|\*\*(?P<strong>(?:`[^`]*`|[^`])+?)\*\*|<(?P<auto>https?://[^>\s]+)>"
                   r"|(?<![\w*])\*(?P<em>[^\s*](?:[^*`]*[^\s*])?)\*(?![\w*])|\\(?P<escaped>[\\`*_|<>\[\]#])")


class Page:
    def __init__(self, product, path, known):
        self.product, self.path, self.known = product, path, known

    def refuse(self, why, what):
        raise SystemExit(f"{self.product} {self.path}: {why}: {what!r}")

    # -------------------------------------------------------- inline text
    def address(self, to):
        """The address of a link on the docs site; None for one that the sources cannot open."""
        if re.match(r"https?://", to):
            return to
        file = to.split("#")[0]
        if not file:
            return None
        path = posixpath.normpath(posixpath.join(posixpath.dirname(self.path), file))
        path = path[:-3] if path.endswith(".md") else path
        return f"/docs/{self.product}/{{version}}/{path}" if path in self.known else None

    def inline(self, text):
        out, at = [], 0
        for m in TOKEN.finditer(text):
            out.append(html.escape(text[at:m.start()], quote=False))
            at = m.end()
            if m["code"] is not None:
                out.append(f"<code>{html.escape(m['code'].strip(), quote=False)}</code>")
            elif m["to"] is not None:
                to, words = self.address(m["to"]), self.inline(m["words"])
                out.append(f'<a href="{html.escape(to)}">{words}</a>' if to else words)
            elif m["strong"] is not None:
                out.append(f"<strong>{self.inline(m['strong'])}</strong>")
            elif m["auto"] is not None:
                out.append(f'<a href="{html.escape(m["auto"])}">{html.escape(m["auto"], quote=False)}</a>')
            elif m["em"] is not None:
                out.append(f"<em>{self.inline(m['em'])}</em>")
            else:
                out.append(html.escape(m["escaped"], quote=False))
        out.append(html.escape(text[at:], quote=False))
        done = "".join(out)
        left = re.sub(r"<code>.*?</code>|<a [^>]*>", "", done)
        if "](" in left or "**" in left or "`" in left:
            self.refuse("Markdown left in a text", text)
        return done

    def cells(self, line):
        """The cells of a table row. A pipe in a code span or behind a backslash is text."""
        line = line.strip().removeprefix("|")
        cells, cell, i, tick = [], "", 0, False
        while i < len(line):
            if line[i] == "\\" and line[i + 1:i + 2] == "|":
                cell, i = cell + "|", i + 2
                continue
            if line[i] == "`":
                tick = not tick
            if line[i] == "|" and not tick:
                cells.append(cell.strip())
                cell = ""
            else:
                cell += line[i]
            i += 1
        if cell.strip():
            cells.append(cell.strip())
        # An empty default is written as an empty code span.
        return ["" if c == "``" else c for c in cells]

    # -------------------------------------------------------- blocks
    def blocks(self, lines):
        out, i = [], 0
        while i < len(lines):
            line = lines[i]
            if not line.strip():
                i += 1
            elif m := FENCE.match(line):
                end = next((j for j in range(i + 1, len(lines)) if lines[j].strip() == "```"), None)
                if end is None:
                    self.refuse("a code block without an end", line)
                pad = len(m[1])
                code = "\n".join(x[pad:] if not x[:pad].strip() else x for x in lines[i + 1:end])
                out.append({"kind": "code", "attrs": {"code": code, "language": m[2] or None}})
                i = end + 1
            elif m := HEADING.match(line):
                if len(m[1]) == 1:
                    self.refuse("a second title", line)
                out.append({"kind": "heading", "attrs": {"level": len(m[1]), "text": self.inline(m[2])}})
                i += 1
            elif line.lstrip().startswith("|"):
                end = i
                while end < len(lines) and lines[end].lstrip().startswith("|"):
                    end += 1
                if end - i < 3 or not RULE.match(lines[i + 1]):
                    self.refuse("a table without a header", line)
                out.append(self.table([self.cells(x) for x in (lines[i], *lines[i + 2:end])]))
                i = end
            elif line.startswith(">"):
                end = i
                while end < len(lines) and lines[end].startswith(">"):
                    end += 1
                inner = self.blocks([x[1:].removeprefix(" ") for x in lines[i:end]])
                out.append({"kind": "callout", "attrs": {"tone": "note", "title": ""}, "children": inner})
                i = end
            elif ITEM.match(line):
                i = self.list(lines, i, out)
            elif re.match(r"\s*(<[a-zA-Z/!]|:::|\{[%{]|---\s*$|===|    )", line) and not re.match(r"\s*<https?:", line):
                self.refuse("not known to this reader", line)
            else:
                end = i + 1
                while end < len(lines) and lines[end].strip() and not (
                        HEADING.match(lines[end]) or FENCE.match(lines[end]) or ITEM.match(lines[end])
                        or lines[end].startswith((">", "|"))):
                    end += 1
                out.append({"kind": "paragraph", "attrs": {"text": self.inline(" ".join(
                    x.strip() for x in lines[i:end]))}})
                i = end
        return out

    def table(self, rows):
        header, *rows = rows
        if self.path == "reference/config/index":
            keep = [header.index(c) for c in CONFIG_COLUMNS]
            rows = [r for r in rows if r[0].strip("`").startswith(CONFIG)]
            header, rows = [header[k] for k in keep], [[r[k] for k in keep] for r in rows]
        for r in rows:
            if len(r) > len(header):
                self.refuse("a row with too many cells", r)
            r += [""] * (len(header) - len(r))
        return {"kind": "table", "attrs": {"header": [self.inline(c) for c in header],
                                           "rows": [[self.inline(c) for c in r] for r in rows]}}

    def list(self, lines, i, out):
        """A list from line `i`. What an item holds besides its text follows the list item as blocks of the page, since
        a list block holds only texts and lists; the list goes on after it."""
        first = ITEM.match(lines[i])
        pad, ordered = len(first[1]), first[2][0].isdigit()
        items = []

        def close():
            if items:
                out.append({"kind": "list", "attrs": {"ordered": ordered}, "children": list(items)})
                items.clear()

        while i < len(lines):
            m = ITEM.match(lines[i])
            if not m or len(m[1]) != pad or m[2][0].isdigit() != ordered:
                break
            body, deep, i = [m[3]], m.start(3), i + 1
            while i < len(lines):
                line, indent = lines[i], len(lines[i]) - len(lines[i].lstrip())
                if line.strip() and indent <= pad and (ITEM.match(line) or not lines[i - 1].strip()
                                                       or HEADING.match(line) or line.startswith((">", "|", "```"))):
                    break
                body.append(line[min(indent, deep):])
                i += 1
            while body and not body[-1].strip():
                body.pop()
            text, *rest = self.blocks(body)
            if text["kind"] != "paragraph":
                self.refuse("a list item that does not start with a text", body[0])
            items.append(text)
            for b in rest:
                if b["kind"] == "list":
                    items.append(b)
                else:
                    close()
                    out.append(b)
        close()
        return i

    def read(self, source):
        """The title, the blocks and the number of sections left out."""
        if source.startswith("---\n"):
            source = source.split("\n---\n", 1)[1]
        source = COMMENT.sub("", source).strip()
        head, _, body = source.partition("\n")
        m = HEADING.match(head)
        if not m or len(m[1]) != 1:
            self.refuse("no title on the first line", head)
        sections, fenced = [[]], False
        for line in body.split("\n"):
            if FENCE.match(line):
                fenced = not fenced
            if line.startswith("## ") and not fenced:
                sections.append([])
            sections[-1].append(line)
        if not "".join(sections[0]).strip():
            sections.pop(0)
        keep, size = [], 0
        for s in sections:
            size += len("\n".join(s))
            if keep and size > BUDGET:
                break
            keep.append(s)
        blocks = self.blocks([line for s in keep for line in s])
        title = re.sub(r"<[^>]+>", "", self.inline(m[2]))
        return html.unescape(title), blocks, len(sections) - len(keep)


def slug(path):
    """The path on the docs site: `reference/config/index.md` is the page `reference/config`."""
    return path.removesuffix("/index")


def sources(product, checkout, spec):
    pages = [(split, path) for split in ("measurement", "tuning") for path in spec[split]]
    known = {path for _, path in pages}
    assert len(known) == len(pages), "a page in two splits"
    rows = []
    for split, path in pages:
        # A link may not lead into the pages of the other split, so each split knows only its own.
        page = Page(product, path, set(spec[split]))
        got = subprocess.run(["git", "-C", checkout, "show", f"{spec['commit']}:docs/{path}.md"],
                             check=True, capture_output=True, text=True).stdout
        title, blocks, left_out = page.read(got)
        text = json.dumps(blocks, ensure_ascii=False).replace("/index\\\"", "\\\"")
        rows.append({"path": slug(path), "split": split, "from": f"docs/{path}.md", "sections_left_out": left_out,
                     "title": title, "blocks": json.loads(text)})
    head = {"product": product, "commit": spec["commit"], "licence": "Apache-2.0"}
    lines = [head, *sorted(rows, key=lambda r: r["path"])]
    (OUT / f"{product}.jsonl").write_text("".join(json.dumps(r, ensure_ascii=False) + "\n" for r in lines))
    print(f"{product}: {len(rows)} pages, {sum(r['sections_left_out'] > 0 for r in rows)} cut")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit(__doc__)
    sources("krishiv", sys.argv[1], KRISHIV)
    sources("vyasa", sys.argv[2], VYASA)
