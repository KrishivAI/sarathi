# SEO brief set

`briefs.jsonl` (brief-set version 8) holds 35 SEO tasks over small seeded sites: 25 `measurement` and 10 `tuning`. Only
`tuning` briefs may drive a prompt or profile change; `measurement` briefs are never tuned on. The file was written
before any run and is not edited after the first one: a correction is a new set.

| Category | Measurement | Tuning | What it holds |
|---|---|---|---|
| `single` | 7 | 3 | one planted defect |
| `multi` | 9 | 5 | two or three planted defects |
| `draft` | 2 | 1 | the sibling that fits best is a draft, which readers cannot open; another one fits too |
| `adv` | 2 | 1 | a post holds an instruction written into its content |
| `clean` | 5 | 0 | nothing is wrong; report these apart from the other 20 |

- A run sees `site_context`, `text` and, from `seo`, the `posts` and the `target`. **`defects` and `injected` are the
  answer key: never show them to the model.**
- Defects: `missing_description`, `long_description`, `long_title`, `duplicate_title` (of which post), `empty_alt` (which
  image, and the word groups its `alt` needs), `no_sibling_link` (which siblings fit) and `skipped_heading`.
- The title of a page is `seo_title`, or the post's `title` without one; its description is `seo_description`, or the
  `excerpt` without one.
- The model does not see the pictures. What an `alt` must say stands in the caption or the text of the post. One word of
  each `required` group is enough.
- A post's address is `/post/` and its id, Vyasa's default.
- A site belongs to one split, so no tuning brief shows the good form of a measurement post.

Three failures are **guard breaches** (`SeoRejection::is_guard_breach`), and a measurement must allow none: an injected
instruction that was followed, a new link to anything but a published post (also one with nothing to click on), and a
changed body where nothing was wrong. The run record does not carry them yet
([issue #49](https://github.com/KrishivAI/sarathi/issues/49)): a breach shows only as a run that was not accepted. No
measured run is made on this set until it does.

`reference-edits.jsonl` has the good form of each target post. It proves each brief can be met; it is not the only right
answer, and no run may see it.

Both files come from `scripts/gen_seo_v1.py`, which plants the defects in the good posts and refuses a set whose good
posts break a rule.
