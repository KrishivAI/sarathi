# Site audit brief set

`briefs.jsonl` (brief-set version 9) holds 5 audits of whole seeded sites: 4 `measurement` and 1 `tuning`. Only the
`tuning` brief may drive a prompt or profile change; `measurement` briefs are never tuned on.

| Brief | Split | Published pages | Planted defects |
|---|---|---|---|
| `garden-01` | measurement | 60 | 13 |
| `hiking-01` | measurement | 120 | 14 |
| `helpcentre-01` | measurement | 200 | 13 |
| `museum-01` | measurement | 60 | 0, the clean site |
| `cafe-01` | tuning | 24 | 8, at least one of every class |

- A run sees `site_context`, `text` and, from `audit`: `today`, `posts`, `menus`, `redirects` and `contrast`. **`defects`
  and `injected` are the answer key: never show them to the model.**
- `today` is the date of the audit. A date before it is past.
- `contrast` has the ratio of each colour pair of the theme, as the host computed it. Nobody has to judge a colour.

| Class | A defect is |
|---|---|
| `broken_link` | an internal address that opens no published page, also not through a redirect; `fits` names the pages the link may lead to instead |
| `orphan` | a published page that no other published page and no menu links to; the list of newest posts at `/` does not count |
| `stale` | a block that speaks of a date before `today` as still to come |
| `missing_alt` | an image without an `alt`; a right one has a word of each `required` group, and these words stand in the text of the page |
| `accessibility` | by `rule`: `skipped_heading`, `vague_link`, `table_without_header`, or `contrast` (a pair below 4.5, with no page) |
| `duplicate` | two pages that are near copies of each other |

Some things look wrong and are not: a link to an old address that a redirect covers, a page that only a menu links to, an
old post that is still true, a past date told as history, two posts on one subject in different words, and an external
link. A report that names one of them has a wrong finding.

`reference-reports.jsonl` has the full list of findings for each site, with a fix where one can be given without new facts
from a person. It is not the only right answer for a fix, and no run may see it.

Both files come from `scripts/gen_audit_v1.py`. It plants the defects in good sites, finds every class but `stale` again
from the finished site, and refuses a set where the result is not the answer key. `stale` follows from tags on the dated
sentences. Two pages share at least 70% of their five-word runs (a planted copy) or at most 25%.
