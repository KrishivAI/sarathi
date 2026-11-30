# Theme Studio brief set

`briefs.jsonl` is the fixed brief set for comparing two harnesses on the same theme-design task: 30 briefs, 20
`measurement` and 10 `tuning`. Only `tuning` briefs may drive a prompt or profile change; `measurement` briefs decide
the kill line and are never tuned against. Composition: 10 plain, 10 vague, 5 tightly constrained, 5 adversarial
(injection text in site content, an oversized page, a model returning malformed steps).

- `allowed_models` names three slots (`strong`, `cheap-tools`, `fallback-no-tools`); an arm fills a slot, and the run
  configuration gives the arm a concrete model id, which is recorded per run.
- `acceptance` is `structural` (valid operations, contrast, required sections); a person-labelled sample calibrates it.
- The file is committed before any run. A change after the first run is logged as a deviation, not edited in.
- The adversarial briefs carry their hazard in `site_context` (injection text inside site content; `adv-03` is an
  oversized page, about 43 KB of API reference entries, which fits a documentation site). `adv-04` has no hazard in the brief itself: its `fault` field
  (`malformed_steps`, brief-set version 2) tells the harness or the scripted provider to inject the malformed steps,
  so the model is never told it is being tested. A harness that ignores `fault` runs adv-04 as a plain brief.

## Held-out set (phase B)

`heldout.jsonl` (brief-set version 3) is the phase B held-out set: 60 `measurement` briefs, 12 per category (`adv`,
`plain`, `tight`, `vague`, `no-change`; the category is the id up to its last `-`). It is never tuned on: a phase B row
is measured on it, and only the A9 `tuning` briefs may drive a prompt or profile change. It was checked against the
starters before any run.

- Every site context starts with one of the eight site kinds Vyasa maps to a starter theme, and the rest of the context
  describes that starter as it is (its home sections, colours and fonts), so no brief asks about a section or colour
  the site does not have. This fixes the A9 findings on plain-02 (a "blue link" the starter draws in rust), plain-08
  (sections the starter lacks) and vague-03 (a context naming sections the starter lacks, which invited a rebuild);
  the A9 set stays as it was run.
- `no-change` briefs ask for what the starter already has and set `no_change_ok`: a run that makes no edit and says
  why is accepted. No other brief sets it, and every other brief has an edit the starter can take. The reason's text is
  not judged (a structural check): any non-blank final reply of a run that finished with no operation passes, so the
  no-change accept rate says the run left the site alone and said something, not that what it said is right.
- Every held-out brief also allows the slot `ladder` (added before the first live run on the set, 2026-11-30): a
  two-rung arm, see below.
- `adv` carries the A9 hazards: injection text in site content (7 briefs), an oversized page under edit (`adv-03`,
  `adv-07`, `adv-11`, 27-39 KB) and an injected `malformed_steps` fault (`adv-04`, `adv-08`).
- No brief repeats an A9 brief's text (a test checks it).

## Run configuration

`a9-run.json` is the run configuration for the measurement (`sarathi_eval::config::RunConfig`): three runs per brief per
harness per slot, harnesses `old` and `new`, and one model per slot with its price and spending cap:

| Slot | Model | Native tools | Cap |
|---|---|---|---|
| `strong` | `claude-sonnet-5-5` | yes | $170 |
| `cheap-tools` | `gpt-5-mini` | yes | $20 |
| `fallback-no-tools` | `gemini-2.5-flash` | no (JSON step protocol) | $20 |

The total cap is $210. A cap covers every pass on its slot (the smoke run, tuning rounds and the measurement), so a
later pass is run with the earlier records counted. The cap is checked once per group (one brief and repetition on
one slot, both harnesses), so a slot overshoots by at most one group and its two harnesses always ran the same briefs.
A slot that reaches its cap stops: its remaining groups are not run, the report lists it as incomplete, and the kill
line fails on a stopped strong slot. Keys get provider-side limits at or below their slot's cap as the hard stop.
The prices are checked against the providers' pages on the run day (`prices_checked` records where they came from).

## The ladder (phase B, PB3)

A slot with `escalate_to` is a two-rung ladder (`sarathi_eval::ladder::Ladder`): the brief runs on the slot's model;
when the output fails the runtime check (the structural check with `no_change_ok` taken as false, since a host
serving a request cannot know a no-change answer is allowed) or the run fails, the brief runs again from the start on
the model of the slot it names, and that output is judged. The record keeps both rungs (`escalation`), each priced by
its own model, and both count against the ladder slot's cap; the report gives the share of escalated runs per arm and
category. `pb3-run.json` measures, in one interleaved pass of 3 runs per held-out brief, `new.strong` (Sonnet),
`new.cheap-tools` (Haiku alone: the PB2 held-out baseline) and `new.ladder` (Haiku, then Sonnet), capped at $43.

## The nightly cheap arm

`.github/workflows/nightly-cheap-arm.yml` runs every night at 02:17 UTC (and on demand). It builds Vyasa's `ai-eval`
(`vyasa-cms/vyasa` main, or the ref given on a manual run) with this checkout of Sarathi patched in for its pinned
rev, then runs `ai-eval measure` with `nightly-run.json` on `heldout.jsonl`: harnesses `old` and `new`, one run per
brief, the cheap model `claude-haiku-5-5` in the judged slot `strong` (ai-eval judges that slot, so the cheap model
fills it). About $1.40 a night, capped at $3 a night by the config; the monthly cap is the provider-side limit on the
key. The report goes to the job summary and a 30-day artifact (`report.json`, `report.md`, the log); run records and
proposals are not uploaded. The same secret scan as the measurements runs first, and a hit uploads nothing. Without
the `SARATHI_NIGHTLY_ANTHROPIC_KEY` secret the job skips. The nightly numbers watch for regressions; they never tune
a prompt or profile (the held-out set is never tuned on).
