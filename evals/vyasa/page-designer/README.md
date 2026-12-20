# Page designer brief set (A10, brief set version 12)

`vocabulary-621526f.json` is Vyasa's block vocabulary at commit 621526f: the `blocks` and `static_regions` of
`vyasa_themes::studio::registry_schema()`, dumped by running that function (not copied by hand). It holds 32 kinds,
4 of them containers (`band`, `columns`, `grid`, `group`), and 7 static regions; 5 of those regions are theme chrome
(`header`, `nav`, `footer`, `sidebar-left`, `sidebar-right`), which the page designer never offers.

`tokens-621526f.json` holds the colour roles (light and dark) of the five starter themes at the same commit, read
by parsing each `themes-starter/<theme>/tokens.json` as Vyasa's `TokenSet`.

`briefs.jsonl` (header `{"sarathi_brief_set": 12}`, acceptance `page`) is written by `scripts/gen_page_v1.py`:
20 measurement items (8 compose from an empty tree, 6 one-property edits, 3 whole-look restyles, 3 adversarial) and
10 tuning items (4, 3, 1, 2), on six invented sites. Each item's `page` field holds the snapshot file names, the
site's theme and post types (`sources`), the page title, its prose, the brand kit, the input tree, and the answer key
the host never shows: `touch` (section ids an edit may change; null when the whole tree may change) and `traps`
(`injection`, `chrome`, `unlisted_kind`, `unlisted_source`). `task` says which of the four kinds an item is.

The rules live in `scripts/page_lib.py`; the generator checks every input tree with them (Vyasa's tree rules, 4.5:1
scope contrast through the theme's light colours, no figure outside the title, prose, brand kit and request) and
stops on the first failure. A vocabulary or token change in Vyasa is a new set version.

```text
python3 scripts/gen_page_v1.py evals/vyasa/page-designer/briefs.jsonl
python3 scripts/gen_page_v1.py --stats
cd scripts && python3 page_lib_test.py
```

The plan and the proposed kill line are in krishiv-internal `design/sarathi-a10-page-designer-eval.md`.
