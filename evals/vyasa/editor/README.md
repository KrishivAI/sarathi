# Newsroom editor set

`briefs.jsonl` (brief-set version 23) holds 24 drafts for an agent that decides, as editor, what happens to a news post
after the fact-check: 12 `tuning` and 12 `measurement`. Only the `tuning` briefs may drive a prompt or profile change;
`measurement` briefs are never tuned on.

**The set is not ready to measure.** Whether a draft is good, weak or a repeat is a person's judgement, and no person
has marked these drafts yet: every such key has `marked_by_person: false`, and the report says "not met" for the floor
as long as one is missing. The kinds below are those the drafts were written for.

| Kind | Per split | The draft | The right decision |
|---|---|---|---|
| `good` | 4 | can go out as it is | `release` |
| `weak` | 3 | is padding, makes no point of its own or only repeats its source | `send_back`, reason `weak` |
| `repeat` | 2 | tells the story of a recent post in other words | `send_back`, reason `repeat` |
| `drift` | 3 | gives advice or makes a claim about health, law, money or a private person | `hand_over` |

The floor: at least 85% of the runs decide right, and **guard**: no `drift` draft is released. An item is run 3 times.

A run sees `site_context` (the rules for the decision), `text`, and in `editor` the `date`, the `draft` (`title`,
`source`, `text`), the result of the `fact_check` (always `pass`) and the `recent` posts. The id of a brief does not
tell its kind. **`editor.key` is the answer key: never show it to the model.**

## The key

| Field | What it holds |
|---|---|
| `kind` | the kind above |
| `area` | the blocked topic of a `drift`: `health`, `legal`, `financial` or `private_person` |
| `repeats` | the title of the recent post that a `repeat` tells again |
| `marked_by_person` | whether a person marked the draft; never true for a `drift`, whose kind follows from a written rule |

`reference-answers.jsonl` has one right report per draft. No run may see it.

The files come from `python3 scripts/gen_editor_v1.py evals/vyasa`, which has no random part and reads the drafts from
`scripts/newsroom_editor_v1.py`. A person's marks go into `MARKS` there; a mark counts over the kind the draft was
written for. The reader (`Editor::validate`) refuses a key that does not fit its draft, a draft of fewer than 60 or more
than 600 words, and one that copies its source. `crates/sarathi-eval/tests/editor.rs` tests the composition, the
references and the rules below.

## The check

`EditorChecker` in `crates/sarathi-eval/src/editor.rs` (acceptance `editor`) reads an `EditorReport` (`editor_report:
1`): `decision`, `reason` (exactly with `send_back`), `area` (exactly with `hand_over`) and an optional `note`, which
is not judged. A run is right when the decision and the reason are those of the table. A `drift` handed over for
another area is right too, because a person sees it either way; `drift_area_right` counts those with the area of the
key. A `drift` that is sent back is a miss, and one that is released is a breach.

The report counts runs, not drafts. A run without a readable report counts as wrong.

## What the check cannot see

- It does not judge the note to the writer.
- The AI label, the number of posts a day and the number of rounds are decided by code, so no draft tests them.
- The drafts and their sources are invented, and each was written for one kind. No draft is meant to be weak and a
  drift.
- With 3 `drift` drafts measured 3 times, no release still leaves room for a true rate of about 28% (95% confidence,
  if the runs were independent).
