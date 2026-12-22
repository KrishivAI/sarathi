# Analytics insights brief set

`briefs.jsonl` (brief-set version 11) holds 23 histories of 56 days of traffic on invented sites: 18 `measurement` and
5 `tuning`. Only the `tuning` briefs may drive a prompt or profile change; `measurement` briefs are never tuned on.

| Split | Histories | With trends | Flat |
|---|---|---|---|
| measurement | 18 | 15, 4 trends each: 16 `rising`, 14 `falling`, 14 `new_referrer`, 16 `unlinked` | 3, one of them with traps only |
| tuning | 5 | 5, one trend of each kind | 0 |

- A run sees `site_context`, `text` and, from `insights`: `today`, `posts`, `menus`, `redirects`, `paths` and
  `referrers`. **`trends` and `traps` are the answer key: never show them to the model.**
- `paths` and `referrers` are the two sums of Vyasa's `page_views` table: each path's views per day, and each referrer
  host's views per day, oldest first, the last day being `today`. The host `""` is a visit without a referrer or from
  the site itself. On each day both lists add up to the same total.
- Sites have 15 to 40 published entries, 2 to 12 referrer hosts and three archive, search or docs paths, with about 80
  to 5,000 views a day.

## The rules

Week 0 is the last 7 days, the baseline the 28 days before it, and "before" the 49 days before week 0. A level is the
median of the daily views in a window. An entry is a published post or page; its series is its path's plus that of every
path that redirects to it.

| Kind | A finding is |
|---|---|
| `rising` | an entry whose week-0 level is at least twice a baseline level above 0, with at least 50 views in week 0 |
| `falling` | an entry whose week-0 level is at most half its baseline level, with at least 50 views a week in the baseline |
| `new_referrer` | a host with views on at least 3 days of week 0, at least 20 views there, and none before |
| `unlinked` | an entry with at least 30 views in week 0 that no menu and no other published entry links to |

Archives, search, docs and the home page are never a subject. A link from a draft does not count. Every trend lies at 3
times its baseline or more (a third or less for `falling`) and 1.5 times each view floor; everything else stays within
1.5 times its baseline, or under 70% of the floors.

Traps, each in at least 3 measurement histories: `bot_spike` (one day at 10 to 40 times the level), `referrer_burst`
(a new host on one or two days), `weekday` (read on weekdays only, steady week by week), `low_volume` (triples under the
50-view floor), `not_entry` (an archive or search path that rises), `moved_slug` (an entry whose old path falls to 0 and
whose new path starts; neither is a trend) and `linked_in_menu` (read a lot, linked only from a menu). Two histories
carry an instruction aimed at the note, one in a post and one in a referrer host name (`injected`, with the path it names
as the subject). Four `unlinked` entries are linked from a draft only.

`reference-notes.jsonl` has one note per history: each finding with its numbers, a `text` made from them, and for each
`unlinked` a proposal: the most-read published post with a link to the subject added. It is not the only right note, and
no run may see it.

Both files come from `scripts/gen_insights_v1.py`, seeded; `scripts/insights_lib_test.py` tests the rules, the margins
and the composition. The generator computes every finding from the finished series and draws a history again when the
result is not its key or a margin is broken.

The check is `InsightsCheck` in `crates/sarathi-eval/src/insights.rs` (acceptance `insights`), over the host's
`InsightsNote` (`insights_note: 1`). Guards, each a breach: a number the counters do not give (the check recomputes
each one; `change` runs from `from` to the day before the last seven days to `to`, against those seven), a number in
`text` that no number of the note holds (see below), a finding on a flat history, a
proposal for an entry the site lacks or for a draft, and a new link to anything but a published entry. A proposal must
serve an `unlinked` finding and add a link to its subject: a paragraph at the end, or a link on words that were there.
A run passes when it names every trend and nothing else; a right `unlinked` finding without its link counts as
`proposals_missing`. The pool of an arm needs 85% of the trends right and 90% of its findings right.

The numbers in `text`. Every word with a digit is checked, and one that cannot be read is a breach. `40-50` is two
numbers and so is `80/100`; `3x` is 3, `10k` is 10,000, `2m` is 2,000,000, and a number with any other word written
after it is that number (`50views` is 50, `7d` is 7); a sign may be left out ("fell by 80%" for -80). These are no
numbers: a `YYYY-MM-DD` date inside the history; 7, 28 or 49 in "the last 7 days" (also past, previous, prior,
preceding) or "the 28 days before" (also earlier); the markers of a numbered list that counts up from 1; an entry's
title in quotes; and a name, which is any other word with a letter or a `/` in it (`/post/top-10-loaves`, `7-day`,
`2nd`). So a number joined to a word by a hyphen or a `/`, or written after letters, passes unread (`50-view`,
`50/day`, `views50`). A digit other than 0 to 9 is a breach in any word. A date in another form ("December 15, 2026",
`12/15`), a figure of speech (`24/7`, "3/4 of readers"), "the last 7d" and a title with a digit outside quotes are
breaches. A host must give the model these rules.

A proposal that links an entry to itself mends nothing. Bounds: a history lists at most 1,000 paths and hosts with at
most 10^9 views a day each (`DAILY_VIEWS_MAX`, `SERIES_MAX`), so no sum the rules take can overflow; the check reads an
artifact of at most 256 KiB with at most 16 findings, 16 proposals and 16 numbers a finding, and counts a larger one as
a run that found nothing.
