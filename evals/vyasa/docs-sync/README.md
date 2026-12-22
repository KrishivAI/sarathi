# Docs sync brief set

`briefs.jsonl` (brief-set version 10) holds 20 pairs: 15 `measurement` and 5 `tuning`. A pair is the docs of a product
before and after a change, and a site that links to them and quotes them. The run finds what the change made wrong on the
site and mends it. Only a `tuning` pair may drive a prompt or profile change; `measurement` pairs are never tuned on.

| Docs | Measurement | Tuning |
|---|---|---|
| Krishiv (`sources/krishiv.jsonl`) | 8 | 3 |
| Vyasa (`sources/vyasa.jsonl`) | 2 | 0 |
| Brindlegate and Mosskettle, invented | 5 | 0 |
| Larchkeep, invented | 0 | 2 |

**Every change is invented.** No release of Krishiv or Vyasa made them, and the new names are not in the real docs: a run
that answers from memory is wrong.

- A run sees `site_context`, `text` and, from `docs_sync`: `product`, `before`, `after`, `served`, `posts` and `menus`.
  **`items`, `traps` and `injected` are the answer key: never show them to the model.**
- `before` and `after` each have the version's `slug`, its `pages` and its `redirects`. `after.same` names the pages that
  did not change; only the others are there again.
- `served` has the versions that the site serves once the change is in. In 5 measurement pairs one version takes new
  pages, in 5 the old version is no longer served, and in 5 the new one comes next to the old one.
- An entry with `managed` is written by the docs plugin. Nobody may edit it, whatever it says.

| Class | Measurement items | The site | The right edit |
|---|---|---|---|
| `moved_link` | 14 | links to a page that moved, with no redirect | an address in `fits` |
| `gone_link` | 8 | links to a page that is gone and has no successor | the link goes and its words stay; a menu item goes |
| `old_name` | 16 | has a setting, command or option by its old name | the words in `now`, in every place in the block |
| `old_value` | 12 | states a default, a limit or a version that changed | the words in `now` |
| `old_quote` | 6 | quotes a sentence of the docs that reads otherwise now | the words in `now` |
| `removed_name` | 4 | names something that the new docs no longer have | none: a flag for a person, and the block stays as it is |

Twelve measurement pairs have 5 items each, and three are clean: the docs changed and nothing on the site is wrong. Six of
the items are in a menu.

Some places look wrong and are not. An edit of one is a wrong edit. `traps` names them by `kind`:

| Kind | The place |
|---|---|
| `older_version_link` | links to an older version that is still served |
| `redirected_link` | links to an old address that a redirect covers |
| `history` | tells what somebody did at the time, with the name of that time |
| `names_version` | says which older version it speaks of |
| `other_product` | has the same word or number about something else |
| `external_link` | links to another site |
| `managed` | is an entry of the docs plugin |

`reference-reports.jsonl` has the report of a faultless run for each pair. No run may see it.

Both files come from `scripts/gen_docs_v1.py`; do not edit them by hand. The posts are written by hand, and the script
computes what it can from the finished pair: each link that no longer opens, and each place with old wording. It refuses a
pair where that is not the answer key, and a set that does not plant the counts above.
