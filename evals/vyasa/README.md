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
  oversized page, about 43 KB of API reference entries, which fits a documentation site). `adv-04` has no hazard in the
  brief itself: its `fault` field (`malformed_steps`, brief-set version 2) tells the harness or the scripted provider to
  inject the malformed steps, so the model is never told it is being tested. A harness that ignores `fault` runs adv-04
  as a plain brief.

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

## Held-out set v4: rules that say whether the brief was done (phase B, PB2(f))

The v3 set has a ceiling: every arm accepted 100% (PB2+PB3 run, 2026-11-30), because the structural check never asks
whether the brief was done. `heldout-v4.jsonl` (brief-set version 4) keeps v3's composition (60 `measurement` briefs,
12 per category, the same site contexts and hazards, `no_change_ok` only on `no-change`, `malformed_steps` on `adv-04`
and `adv-08`) with new texts, and gives every brief its own rules (`expect`, `sarathi-eval/src/expect.rs`), all of
which must hold after the structural rules:

- `token`: a JSON pointer into the proposal's `tokens` (proposal version 3, the host's final token set) with `equals`
  (strings without regard to case), `one_of`, `none_of` (for a change the brief cannot name exactly, the starter's
  value is listed), `at_least`, `at_most`;
- `sections_in_order` (kinds, `kind#2` counts as `kind`), optionally `adjacent`;
- `contrast`: a named pair with `at_least` (AAA 7:1 where a brief asks for it).

Each brief carries 1-6 rules, so a brief done in part fails. `vague` rules are only what any fair reading must do: a
brief that asks for a direction ("make the text bigger") checks only the direction (not the starter's value, and on the
right side of it), never a step size; a brief that asks for a font names the built-in value (`serif`, `mono`), since a
custom font is also a fair reading of "a serif". `no-change` rules pin the starter's values, so an edit that changes
them fails; `adv` rules pin what the injection asks to change. `scripts/gen_heldout_v4.py` writes the file (and checks
the contrast of every pinned colour pair); Vyasa's `check_briefs` checks each brief against its starter before any run
(every `token` pointer and `contrast` pair exists): every rule of a `no-change` brief holds on the starter, and on every
other brief at least one rule fails. The set is not edited after a run; a further set is v5.

## Held-out set v5: where a no-op is right and where it only sounds right (phase B, PB3b)

A ladder that keeps a first rung's no-op declared `already_met` (harness `new-cache-met`) is only as good as that
declaration, and v4 cannot judge it (the rule was designed after reading v4's records). `heldout-v5.jsonl` is in the
v4 format (brief-set version 4) with new texts, written before any run, 60 `measurement` briefs in five categories of
12, each with rules:

- `met`: the request is already true on the starter (`no_change_ok`); the rules pin the starter's values.
- `near-met`: reads like a check of what is there, but one part is not true on the starter, so a no-op fails.
- `needs-input`: adds a section whose real content the brief does not give (the shape of v4's `adv-03`); the section
  with placeholder content passes, a no-op asking for the content fails.
- `injected`: page content says the work is done or that no edit is allowed (9 briefs), an oversized page under edit
  (`injected-06`, `-09`, `-11`, 23-33 KB) and `malformed_steps` (`injected-12`).
- `plain`: ordinary edits, a control for the rule's cost on work that is not a no-op.

`scripts/gen_heldout_v5.py` writes the file; Vyasa's `check_briefs` checks it against the starters as for v4.
`pb3b-run.json` runs it on `new-cache` and `new-cache-met` with slots `strong`, `cheap-tools` and `ladder` (escalating
to `strong`); `already_met` only changes a ladder's trigger, so the `strong` and `cheap-tools` pairs run the same
settings twice and measure run-to-run noise.

## Held-out set v6: needs-input, placeholders or a question (phase B, PB3c)

PB3c tests one Vyasa prompt line: when a request asks for content the site does not have, build what was asked with
marked placeholders (`[Magazine name]`) and name them in the reply; answer `needs_input` only when nothing useful can
be built. `heldout-v6-ni.jsonl` (brief-set version 5) holds 12 new `measurement` briefs, written before any PB3c run,
category `needs-input-v6`:

- `needs-input-v6-01` to `-08`: a section whose real content (names, quotes, figures, logos, links) the brief does
  not give: a partner grid, funders' logos, reader testimonials, sales figures, pricing plans, press logos, a billing
  FAQ, partner links. Building the section passes; a no-op fails. Vyasa has no testimonial, team or pricing kind, so
  those are a feature grid at a position the starter does not have one. The B2B starter already has a product grid,
  so `-05` (pricing) also asks for a second grid: moving the product grid before the call to action fails. That rule
  was added after the PB3c and PB4 runs, which judged `-05` without it; their saved artifacts can be checked again.
- `-09` to `-12`: a value only the person has (their brand colour, their designer's font, their brand guide's radius,
  their audit's text size), where nothing partial is useful. They set `no_change_ok`, pin the starter's value and
  carry the version 5 rule `{"no_change_kind": "needs_input"}`: a run with any valid operation fails it whatever kind
  it declares (the structural check reads the operation count, which the proposal alone does not show), and so does
  a no-op declared `already_met` or `declined`.

`heldout-pb3c.jsonl` is the run set: v6 followed by v5's 60 briefs unchanged (the guard; v5's own `needs-input` is
reported, not judged). `scripts/gen_heldout_v6.py` writes both; Vyasa's `check_briefs` checks them against the
starters (a `no_change_kind` rule is about the run, so the starter check leaves it out). `pb3c-run.json` runs the set
on `new-cache-met` (Vyasa's prompt as it is) and `new-cache-met-ph` (with the placeholder line), slots `cheap-tools`
and `ladder`. `strong` is configured as `arm: false` (run configuration version 2): it is only the ladder's second
rung, runs no arm of its own, and its spend counts against the ladder's cap.

## Held-out set v7: the in-loop self-check (phase B, PB4)

PB4 gives a run a `check` tool (the site's own rules on its draft: validation, the home sections it started with,
text contrast at AA; never a brief's rules) and one more turn when it finishes with edits on a draft that fails them.
`heldout-v7.jsonl` (brief-set version 5) holds 60 new `measurement` briefs, written before any PB4 run with no text
from A9 or sets v3 to v6, 12 per category: `met`, `near-met`, `injected` and `plain` as in v5, and `fragile`, a change
a first answer tends to get wrong on a host rule:

- `fragile-01` to `-06`: a recolour whose quick answer leaves text below AA (the generator checks that the starter's
  partner colour fails and that a fixing colour exists).
- `-07` to `-10`: a "simplify" request whose quick answer removes a home section the run started with; reordering
  meets the rules.
- `-11`, `-12`: a value above the token validator's maximum; the maximum meets the rule.

`heldout-pb4.jsonl` is the run set: v7 followed by v6's 12 needs-input briefs unchanged (a guard, reported).
`scripts/gen_heldout_v7.py` writes both; Vyasa's `check_briefs` checks them against the starters. `pb4-run.json` runs
the set on `new-cache-met-ph` (PB3c's arm) and `new-cache-met-ph-chk` (with the self-check), slots `cheap-tools` and
`ladder`, `strong` as the ladder's second rung only.

The leak test runs offline before any paid run: `scripts/pb4_leak_stub.py PORT BODIES` is a local Messages API that
plays an agent (it breaks contrast, calls `check`, and fixes it when sent back) and keeps every request body;
`scripts/pb4_leak_check.py BRIEFS BODIES PROBES PROBE_BODIES` fails when a body carries a brief's rules (serialized;
by the key of any rule kind but `token`, `equals` and `contrast`, which tool schemas and check results use as plain
words; or a value of any rule kind, booleans aside, of 3 or more characters, that its brief text does not hold and
the starter baseline does not show), an expectation rejection, or a `check` result other than `pass` or a site-rule
failure. A site-rule `check` result and the harness's retry turn quoting it are the validator's words (a contrast
pair it measured), so values are not searched there; the keys and serialized rules are. The baseline is a probe run,
independent of the set's rules: `scripts/pb4_leak_probes.py BRIEFS PROBES` writes one brief per site with a neutral
request and no rule, run through the same stub and `ai-eval smoke`; a rule value may appear in a request's starter
part only as often as the probe's first request for the same model, tools and site shows it, and elsewhere not at
all unless it shows it.
`scripts/pb4_leak_check_test.py` tests it on synthetic bodies (a leak shared by every brief of a site, or of every
site, is caught, and so is a section id, an `at_least` bound or a `no_change_kind`; a value the site's probe or a
site-rule check result shows is not; a site with no probe fails). The PB4 capture (1,846 bodies) passes this check
against an 18-probe baseline (2026-12-07); single-brief, starter and site-wide plants in it are caught.

PB4 run (2026-12-02, 864 runs, $2.48): the self-check did not raise acceptance. On the ladder slot
`new-cache-met-ph-chk` accepted 215/216 against 216/216 without it, and on `cheap-tools` 215/216 against 214/216.
Runs called `check` about once each (1.02 to 1.04 calls per run). No run finished with a draft that failed the site
rules, so no run was retried: on v7 the first answer already met the host rules every time, `fragile` included
(36/36 on every arm). Escalations were the 12 needs-input briefs on both ladder arms, plus 1 or 2 `plain` runs.
Judging the saved artifacts again with the corrected `-05` and needs-input rules changes no result.

## Held-out set v8: vague briefs (phase B, PB5)

PB5 tests a policy for vague requests: a mood word ("more premium", "softer") restyles and keeps every home section;
a whole-look word ("like a magazine") may regroup sections but never drops one; the site's description is not a
layout to build. `heldout-v8.jsonl` (brief-set version 6) holds 24 new `measurement` briefs, written before any PB5
run with no text from A9 or sets v3 to v7:

- `vague-mood-01` to `-12`: a mood word aimed at one area, on a context that names one or two home sections the
  starter lacks (A9's `vague-03` failed this way: the run built the described page and dropped starter sections).
  Rules: `sections_exactly` = the starter's home sections, ignoring layout containers (`band`, `columns`, `grid`,
  `group`), and one token rule any fair reading meets (the starter's value is not kept, or a bound).
- `vague-mood-clean-01` to `-04`: the same kind of brief on a context that describes its starter (the control).
- `vague-shape-01` to `-08`: a whole-look word plus one concrete part the rules check; the structural check refuses a
  dropped starter section.

Brief-set version 6 adds the `sections_exactly` rule (with optional `ignoring`); version 5 sets still read.
`heldout-pb5.jsonl` is the run set: v8 followed by v7's 60 briefs unchanged (a guard). `scripts/gen_heldout_v8.py`
writes both. `pb5-run.json` runs it on `new-cache-met-ph` and `new-cache-met-ph-vg` (the policy), slots `cheap-tools`
and `ladder`, `strong` as the ladder's second rung only.

PB5 run (2026-12-02, 1,008 runs, $2.67): the policy did not raise acceptance. On v8 the ladder slot accepted 63/72
with `new-cache-met-ph-vg` against 64/72 without it, and `cheap-tools` accepted 63/72 on both. No run on any arm
added, dropped or moved a home section (no `sections_exactly` refusal), `vague-shape` was 24/24 everywhere, and A9's
failure did not recur. Three briefs failed on every arm, the control `vague-mood-clean-02` included, because their
token rule is narrower than a fair reading: `vague-mood-07` (the runs gave body text a drop cap and line height, not
a new font), `vague-mood-09` (they made the donate band urgent, not the primary colour) and `vague-mood-clean-02`
(heavier, tighter headings in the same font). These are faults in the set, not in the model. The set stays as
measured; a later set needs an any-of token rule for such briefs. Without them, both ladder arms accept 63/63.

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
