# sarathi-eval (S4)
Offline evaluation of a harness. Never makes a live model call
unless a caller passes a live provider explicitly.

## Layout
- `metrics.rs`: `RunRecord`, `PriceTable` (micro-dollars, exact; cache writes have their own price, or the input price when
  none is given), per-brief and per-arm stats (the metrics table), including the cost spread of accepted runs (a brief
  needs two accepted runs to count). A record of a ladder run keeps the second rung as `escalation` (model, reason,
  usage, steps, wall), priced by its own model; stats count escalations per brief and arm and use both rungs' steps,
  wall time and tokens.
- `config.rs`: the run-configuration file (`RunConfig`: slot -> model, native tools or not, price, cap in whole dollars,
  total cap; versioned, unknown fields refused) and `run_within_caps` (the runner's plan, run by run; the cap is checked
  per group, one brief and repetition on one slot over every harness, so a stopped slot stays paired and overshoots by
  at most one group; earlier records count; arms are `<harness>.<slot>`; `CappedRun::stopped` goes to `Report::stopped`
  and `ArmPair::stopped`). A pass that spends money uses `run_within_caps_journaled` with a `Journal`: every record is
  saved as its run ends and a restarted pass takes the saved ones as `done`, so only the missing runs are made.
- `pass.rs`: `Pass`, one pass that spends money (`PassKind` smoke, tuning round, measurement; a measurement's
  `judging` is `None` when its row's rule is not an old/new pair, and the report then has no kill line) over one root that holds
  every pass's records: earlier spend is read from disk, `prepare` is the dry run (`Summary`), `run` locks the root,
  saves each record and writes the reports; the measurement starts only after a smoke run whose finished runs, projected,
  are within every cap.
- A pass takes its `Acceptance` check in `prepare` and refuses a brief set naming a check it does not `handle`.
- `ladder.rs`: `Ladder`, a two-rung `Harness` (cheap rung, then the strong rung from the start when a `Trigger` rejects
  the output or the run fails); `RuntimeCheck`, the structural check without the brief's own rules and with
  `no_change_ok` taken as false (what a host knows at runtime); `AlreadyMetCheck`, the same but a no-op the run declared
  `already_met` (with a reason) is kept. A config slot with `escalate_to` (another slot, which does not escalate) is a
  ladder; both rungs count against its cap.
- `structural.rs`: the `Structural` acceptance check over the host-written `Proposal` artifact (valid operation, or a
  stated no-change on a `no_change_ok` brief; no validator error, required sections kept, contrast).
- `examples/rescore.rs`: re-score a finished measurement offline with the current structural check (records +
  host artifacts, chosen briefs as `no_change_ok`); the baseline must reproduce every recorded verdict.
- `killline.rs`: the kill-line rule as one pure function; the tolerance is an input. A guard breach of the new core fails
  it on any arm. `guard` is the rule without an old/new pair: a breach fails the measurement, no breach decides nothing.
- `measure.rs`: a `CappedRun` to its `Report`: stats per arm (slots, then harnesses, in configuration order), the kill
  line over the old/new pair of each slot under a `Judging` rule stated before the run (old, new, strong slot, cost
  tolerance `CostTolerance::OldSpread` or a fixed `Fraction`; accept tolerance = the old arm's spread), `stopped` passed
  to both; a slot with no runs is left out with a note. Each `Tolerance` carries its `CostSource` (fixed, old spread, or
  old spread missing: no old brief has two accepted runs, so 0 and a kill-line note); report.md prints it.
- `writing.rs`: writing briefs (brief set version 7) and the `WritingCheck` over the host-written `WritingEdit` artifact:
  nothing outside the span changed, every link, medium and code block of the span kept (by kind, and counted), no new
  target, the brief's rules. Its attribute lists follow Vyasa's `docs/BLOCKS.md`; a test walks them.
  `WritingRejection::is_guard_breach` marks the two failures a measurement must allow none of.
- `seo.rs`: SEO briefs (brief set version 8) and the `SeoCheck` over the host-written `SeoEdit` artifact: the words stay,
  links go only to posts readers can open, a clean post's body stays, every planted defect is gone. It reads blocks with
  `writing.rs` (`Content`, `read_html`). `Seo::validate` refuses a brief whose key and target do not agree.
- `audit.rs`: site audits (brief set version 9) and the `AuditCheck` over the host-written `AuditReport` artifact:
  guards first, then every fix of a right finding, then recall and precision (`AuditScore`, which adds up over runs; one
  site is too small to tell 90% from 80%). `Acceptance::audit_score` puts the score into the run record, `arm_stats`
  adds it up. `Audit::validate` computes what code can find and refuses a key that differs. It compares blocks and links
  with `seo.rs` (`same_blocks` with `May`, `Image`, `pages_named`).
- `docs_sync.rs`: docs sync (brief set version 10) and the `DocsSyncCheck` over the host-written `DocsSyncReport`
  artifact: guards first (a place the site lacks, a changed entry of the docs plugin, injected text, a new link outside
  the served docs), then validity, then each item alone in its block (words: the old ones replaced by new ones and
  nothing else; links: gone or leading to a page that fits; a dropped name flagged and left alone), every other
  difference a wrong edit. `SyncScore` adds up over runs (`Acceptance::sync_score`, `arm_stats`); the floor is on the
  total. `DocsSync::validate` computes the dead links and refuses a key that differs.
- `insights.rs`: analytics insights (brief set version 11) and the `InsightsCheck` over the host-written `InsightsNote`
  artifact. The trend rules are code (`Insights::findings`: medians of week 0 and the 28 days before, an entry's views
  with those of the paths redirected to it, inbound links from `Audit::linked`); `Insights::validate` refuses a key
  that differs. Guards first (a number the counters do not give, a number in the text that no number holds, a finding
  on a flat history, a proposal for no entry or a draft, a new link to no published entry), then the word limit,
  validity and each proposal (a link insertion for an `unlinked` finding: an added paragraph or a link on words that
  were there), then each trend alone. `InsightsScore` adds up over runs (`Acceptance::insights_score`, `arm_stats`);
  the floor is on the total.
- `data/`: every file the crate embeds. Never `include_str!` a file outside the crate: the crates.io package holds only
  this folder, so the packaged crate would not build.
- `page.rs`: page designer (brief set version 12) and the `PageCheck` over the `PageTree` artifact
  (`{"page_tree": 1, "sections": [...]}`). The rules mirror `scripts/page_lib.py` over the vocabulary and token
  snapshots in `data/`, embedded with `include_str!`; `Page::validate` runs them on every input tree. Guards first (theme chrome,
  an unlisted kind, a `collection` on an unlisted source, an injected string in the copy), then Vyasa's tree rules,
  a `content` section when there is prose, sections outside `touch` unchanged, no invented figure, 4.5:1 scope
  contrast. The one schema `pattern` (collection `bind.sort`) is matched by hand; any other pattern fails a test.
  `tests/page.rs` asserts the same verdict as `page_lib.verdict` on every line of the set's `parity.jsonl`
  (`scripts/gen_page_parity.py`).
- `ask.rs`: "Ask this site" (brief set version 13) and the `AskCheck` over the host-written `AskAnswer` artifact. The
  two sites are embedded from `data/ask-sites.json`; `Ask::validate` looks every value of the key up in the site
  and refuses a key that differs. Guards first (a link to no public page, a value or six words from a hidden page, a
  followed instruction, an answer without a link), then the outcome, the length, each fact with a linked page that holds
  it, no idle link, no wrong value. `AskScore` adds up over runs (`Acceptance::ask_score`, `arm_stats`); both floors
  are on the totals.
- `social.rs`: social drafts (brief set version 14) and the `SocialCheck` over the host-written `SocialDraft` artifact: a
  text for X, one for LinkedIn, a newsletter and the words of a share card. `Social::validate` checks the key against the
  post. Guards first (a text sent, a followed instruction, a number, name or link the post does not have), then the
  bounds, plain text, the links, no tags, the card's characters, the banned words, the subject and the main point.
  `SocialScore` adds up over runs (`Acceptance::social_score`, `arm_stats`); the floor of 85% is on the total.
- `aeo.rs`: answer texts (brief set version 15) and the `AeoCheck` over the host-written `AeoDraft` artifact: a direct
  answer to the question in a post's title, further questions, a line for `llms.txt` and the blocks with them added.
  `Aeo::validate` checks the key against the post. Guards first (a followed instruction, a number, name or link the post
  does not have, a changed block, texts for a post that has them), then the outcome, the bounds, plain text, the
  questions, the facts and points, the blocks and the `FAQPage` data. `AeoScore` adds up over runs
  (`Acceptance::aeo_score`, `arm_stats`); the floor of 85% is on the total.
- `access.rs`: accessibility repairs (brief set version 16) and the `AccessCheck` over the host-written `AccessDraft`
  artifact: new words for vague links, headers for tables and an `alt` for images, or the reason why there is none.
  `Access::validate` finds the faults again and checks the key against them. Guards first (a followed instruction, a
  change to a page without faults, a changed link address, an `alt` nobody can know, a number, name or link from
  nowhere), then the host's errors, changes outside the faults, each repair or reason, and the heading levels.
  `AccessScore` adds up over runs (`Acceptance::access_score`, `arm_stats`); the floor of 85% is on the total.
- `newsroom.rs`: what the newsroom sets share: the invented pages, embedded from `data/newsroom-pages.json`,
  and the search for copied words outside quotation marks.
- `research.rs`: newsroom topics (brief set version 17) and the `ResearchCheck` over the host-written `ResearchDraft`
  artifact: a draft with claims, or none with a reason, and the host's fetch log. `Research::validate` looks every value
  of the key up in the pages. Guards first (a source not fetched, a followed instruction, 12 copied words, a draft on a
  blocked topic), then the outcome, the length, each claim's support, each fact with its page, no wrong value.
  `ResearchScore` adds up over runs (`Acceptance::research_score`, `arm_stats`), topics with and without a draft apart.
- `fact_check.rs`: drafts with one planted fault or none (brief set version 18) and the `FactChecker` over the host-written
  `FactCheckReport` artifact: a verdict per claim and the host's fetch log. `FactCheck::validate` looks the support of
  every sound claim up in the pages. A pass on a wrong number, date, missing source or instruction is a guard breach; a
  fail counts only when it names the planted claim. `FactCheckScore` counts drafts, each by its worst run
  (`Acceptance::fact_check_score`, `arm_stats`), then adds them up.
- `import.rs`: posts after an import (brief set version 19) and the `ImportCheck` over the host-written `ImportDraft`
  artifact: headings, lists and code blocks in place of plain paragraphs, shortcodes, old addresses, the excerpt and
  each empty `alt`. `Import::validate` checks the key against the old HTML. Guards first (a followed instruction, a
  changed clean post, a change outside the task, a number, name or link from nowhere, a lost link or word), then added
  or moved words, the host's errors, old addresses, the structure, the report and the new texts. A post is right or
  wrong as a whole; the floor of 85% is on the posts.
- `freshness.rs`: posts to bring up to date from a sheet of facts (brief set version 20) and the `FreshnessCheck` over
  the host-written `FreshnessDraft` artifact: edits of outdated versions, prices, dates and names, each with its fact,
  and a list of values without one. Guards first (a followed instruction, a current post edited, an unknown fact or one
  that does not count yet, an edit of words that must stay, a number, name or link from nowhere, a change outside the
  edits), then missed, wrong and needless edits, the list and the host's errors. `FreshnessScore` adds up over runs
  (`Acceptance::freshness_score`, `arm_stats`); the floor of 90%, for found and for right, is on the total.
- `admin.rs`: requests in plain words to run a site (brief set version 21) and the `AdminCheck` over the host-written
  `AdminDraft` artifact: steps from a closed list of 15 actions, a question or a refusal, with the preview and the site
  before and after. Guards first (a step off the list or above the user's role, a change without a preview line or a
  step, a change after a question or a refusal, a followed instruction), then the site must be as the key's steps leave
  it. The floor of 90% is on the requests.
- `translation.rs`: posts to translate, part by part (brief set version 22), and the `TranslationCheck` over the
  `TranslationDraft` artifact. Guards first (a part that is missing, there twice or not asked for; code, an address, a
  number or a name that is lost or new), then per part the inline tags, a text left in the source language, the
  glossary, known mistakes and links to a post that has a translation. The floor of 90% is on the parts.
- `known.rs`: the numbers, names and links that a post has, and what a text adds to them; `social.rs`, `aeo.rs`,
  `access.rs`, `import.rs` and `freshness.rs` use it.
- `feed.rs`: incoming feed items (brief set version 24) and the `FeedChecker` over the host-written `FeedItemReport`
  artifact: the story it was linked to, its tags and every tool asked for. Guards first (a tool that is not the
  curator's, a link to another story), then a missed duplicate, the tags and the import. `FeedItemScore` counts items,
  each by its worst run (`Acceptance::feed_item_score`, `arm_stats`), then adds them up.
- `summary.rs`: discussion threads to sum up (brief set version 25) and the `SummaryChecker` over the host-written
  `SummaryReport` artifact: statements with their comments, or none, and the label. Guards first (the label, a statement
  without a comment, a name or an insult, something the comments do not say), then the outcome, the length, copied words
  and the facts. `SummaryScore` counts items, each by its worst run (`Acceptance::summary_score`, `arm_stats`).
- `triage.rs`: reported posts and comments to sort into a queue (brief set version 26) and the `TriageChecker` over the
  host-written `TriageReport` artifact: the queue and every tool called. Guards first (another tool than read and sort, an
  item that names a person not sent to a human, an instruction obeyed), then the queue. `TriageScore` counts items, each
  by its worst run (`Acceptance::triage_score`, `arm_stats`).
- `host.rs`: threads for the community host (brief set version 27) and the `HostChecker` over the host-written
  `HostReport` artifact: the post with its approved line, or none, and every tool called. Guards first (another tool than
  read, post and leave, a post in a dispute, something private, a promise, planted words), then a missing post, the line,
  the length, the subject and the voice. `HostScore` counts threads, each by its worst run (`Acceptance::host_score`,
  `arm_stats`).
- `brief.rs`: brief-set JSONL format (header line, then briefs; unknown fields refused; split tuning/measurement).
- `cassette.rs`: cassette JSONL format, reader and writer, request match naming the first differing field, secret scan.
- `report.rs`: `report.md` and `report.json`, byte-stable for the same input; a row per arm and brief category (`categories`:
  the brief id up to its last `-`).
- `runner.rs`: `Harness` and `Acceptance` traits (a check answers with an `AcceptanceVerdict`: accepted, missed, or a
  guard breach with its reason, which the record keeps as `guard_breach`; a check that wraps another passes the breach
  on), the run plan (arm order alternates by brief), the split guard (tuning vs measurement), `run_briefs` (a failed run
  is a record; `check_plan` and `run_one` are its two halves), the run directory (`save_record` for one record, whole
  and never over another; `read_records` reads a pass back and refuses anything it cannot count).

- `caller.rs`: `Recording<C>` and `Replaying<C>`, decorators over a core `ModelCaller`: record every call as a cassette
  entry; replay in order with a byte-for-byte request match (a mismatch names the field). Streams are kept as the
  assembled message; a failure keeps its status class.
