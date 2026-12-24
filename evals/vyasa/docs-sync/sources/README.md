# Source pages of the docs sync set

Docs pages of Krishiv (59, v0.3.1) and Vyasa (20, v0.4.9) as block documents, copied under Apache-2.0 (`PROVENANCE.md`,
`NOTICE`). **They are changed copies** and not the projects' documentation. They are the raw material of the docs sync
pairs and not a brief set.

The first line of a file names the product, the source commit and the licence. Every other line is one page:

| Field | Value |
|---|---|
| `path` | the page's path on the docs site |
| `split` | `measurement` or `tuning`; a pair uses pages of its own split only |
| `from` | the file at the source commit |
| `sections_left_out` | whole sections cut from the end of a long page |
| `title`, `blocks` | the page, in Vyasa's block format |

What changed against the originals:

- Markdown became blocks; front matter and comments are gone.
- A long page is cut after a whole section.
- A link to a page that is not in the same file and split keeps its words and loses its address. A link to a heading
  loses the heading.
- The table of `reference/config` keeps five groups of keys and four columns.

A link to another page is `/docs/<product>/{version}/<path>`; whoever reads the file puts the version in.

`scripts/docs_sources.py` writes both files from checkouts of the two repositories, at the pinned commits. Do not edit
them by hand.
