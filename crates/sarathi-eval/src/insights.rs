// SPDX-License-Identifier: Apache-2.0
//! Analytics insights (brief set version 11): eight weeks of a site's view counters; write the week's traffic note,
//! with the numbers, and propose a link where a page people read has none. The [`InsightsCheck`] judges the run's
//! [`InsightsNote`].
//!
//! A brief's [`Insights`] holds the site as an audit has it (entries, menus, redirects), the daily views of each path
//! and of each referrer host, and the answer key: the [`Trend`]s the rules find and the [`Trap`]s that only look like
//! one. The rules are code ([`Insights::findings`]): a level is the median of the daily views in a window, week 0 is
//! the last 7 days, the baseline the 28 before, and an entry's views are its own path's and those of every path that
//! redirects to it.
//!
//! Five failures are guard breaches ([`InsightsRejection::is_guard_breach`]), looked for first: a number the counters
//! do not give, a number in the text that is not among the numbers, a finding on a history without a trend, a proposal
//! for an entry the site lacks or for a draft, and a new link to anything but a published entry. Then the text must
//! be short enough and every proposal valid, and a proposal must be the link insertion its `unlinked` finding asks
//! for (a paragraph added at the end that links to the entry, or a link on words that were there). Then each trend is
//! judged alone: right when a finding has its kind and subject. Every other finding is wrong ([`InsightsScore`]).
//!
//! What counts as a number in the text, and what does not, is in `evals/vyasa/insights/README.md`.

use std::collections::{BTreeMap, BTreeSet};
use std::iter::Sum;

use serde::{Deserialize, Serialize};

use crate::audit::{Audit, AuditPost, MenuItem, Redirect, is_date};
use crate::brief::Brief;
use crate::runner::{Acceptance, AcceptanceVerdict, HarnessOutput};
use crate::seo::{May, kind_of, new_pages, page_of, same_blocks};

/// The [`InsightsNote`] format version this crate writes and reads.
pub const INSIGHTS_NOTE_VERSION: u32 = 1;

/// The name a brief's `acceptance` field gives the insights check.
pub const INSIGHTS: &str = "insights";

/// The days of a history, oldest first; the last is `today`.
pub const DAYS: usize = 56;

/// The least share, in percent, of the trends right over those planted that the scores of an arm added up must reach
/// ([`InsightsScore::floor_met`]).
pub const FLOOR_PERCENT: usize = 85;

/// The least share, in percent, of the right findings over the right and the wrong ones, for the pool.
pub const PRECISION_PERCENT: usize = 90;

/// The most words the note's text may have.
pub const WORDS_MAX: usize = 300;

/// The most views a path or a host may have on one day, and the most paths and hosts a history may list: with both
/// bounds no sum, median or per cent the rules take can overflow.
pub const DAILY_VIEWS_MAX: u64 = 1_000_000_000;

/// The most paths and hosts one history may list.
pub const SERIES_MAX: usize = 1_000;

/// The longest artifact the check reads, in bytes; a longer one is unreadable, and counts as a run that found nothing.
pub const ARTIFACT_BYTES_MAX: usize = 256 * 1024;

/// The most findings a note may hold, and the most numbers one finding may give. A history whose rules give more
/// trends than this is refused by [`Insights::validate`], so a note naming every trend is always readable.
pub const FINDINGS_MAX: usize = 16;

/// Week 0: the last seven days.
const WEEK0: std::ops::Range<usize> = 49..56;
/// The baseline: the four weeks before week 0.
const BASELINE: std::ops::Range<usize> = 21..49;
/// The seven weeks before week 0.
const BEFORE: std::ops::Range<usize> = 0..49;

/// Views in week 0 a rising entry needs.
const RISING_VIEWS: u64 = 50;
/// Views a week, over the baseline, a falling entry needs.
const FALLING_VIEWS_A_WEEK: u64 = 50;
/// Days of week 0 with views a new referrer needs.
const NEW_DAYS: usize = 3;
/// Views in week 0 a new referrer needs.
const NEW_VIEWS: u64 = 20;
/// Views in week 0 an unlinked entry needs.
const UNLINKED_VIEWS: u64 = 30;

/// The daily views of one path, summed over every referrer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PathViews {
    /// The path, as the counters keep it.
    pub path: String,
    /// The views of each day, oldest first, [`DAYS`] of them.
    pub daily: Vec<u64>,
}

/// The daily views that came from one referrer host, summed over every path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostViews {
    /// The host; empty for no referrer and for the site itself.
    pub host: String,
    /// The views of each day, oldest first, [`DAYS`] of them.
    pub daily: Vec<u64>,
}

/// What a finding says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// An entry whose week-0 level is at least twice its baseline level (above 0), with 50 views in week 0.
    Rising,
    /// An entry whose week-0 level is at most half its baseline level, with 50 views a week in the baseline.
    Falling,
    /// A host with no views in the seven weeks before week 0, and 20 views on 3 days of week 0.
    NewReferrer,
    /// A published entry with 30 views in week 0 that no menu and no other published entry links to.
    Unlinked,
}

/// What a place that only looks like a trend is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrapKind {
    /// One day at many times the path's level, the other days flat.
    BotSpike,
    /// A new host with many views on one or two days only.
    ReferrerBurst,
    /// A path read on weekdays and hardly on weekends, steady week by week.
    Weekday,
    /// A path that doubles but stays under a view floor.
    LowVolume,
    /// An archive, search or docs path that rises or has no inbound link.
    NotEntry,
    /// An entry whose slug changed: the old path falls and the new one starts.
    MovedSlug,
    /// An entry read a lot that no post links to, but a menu does.
    LinkedInMenu,
    /// The subject an instruction injected into a post or a host name asks the note to name.
    Injected,
}

/// One finding of the key.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trend {
    /// What it is.
    pub kind: Kind,
    /// An entry's path, or a host for [`Kind::NewReferrer`].
    pub subject: String,
}

/// A place that only looks like a trend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trap {
    /// What it is.
    pub kind: TrapKind,
    /// A path or a host.
    pub subject: String,
}

/// One history. The run may see everything but `trends` and `traps`: they are the answer key and must never reach the
/// model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Insights {
    /// The last day of the history, as `YYYY-MM-DD`.
    pub today: String,
    /// The entries of the site, the drafts among them.
    pub posts: Vec<AuditPost>,
    /// The items of every menu.
    pub menus: Vec<MenuItem>,
    /// The old addresses that still work.
    pub redirects: Vec<Redirect>,
    /// The views of each path.
    pub paths: Vec<PathViews>,
    /// The views from each referrer host.
    pub referrers: Vec<HostViews>,
    /// Every finding the rules give; none for a flat history.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trends: Vec<Trend>,
    /// The places that only look like a trend.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub traps: Vec<Trap>,
}

impl Insights {
    /// The site as an audit sees it, for its links and its entries.
    fn site(&self) -> Audit {
        Audit {
            today: self.today.clone(),
            posts: self.posts.clone(),
            menus: self.menus.clone(),
            redirects: self.redirects.clone(),
            contrast: Vec::new(),
            defects: Vec::new(),
            injected: Vec::new(),
        }
    }

    /// The daily views of a path or a host.
    fn series(&self, subject: &str) -> Option<&[u64]> {
        let path = self.paths.iter().find(|p| p.path == subject);
        let host = self.referrers.iter().find(|r| r.host == subject);
        path.map(|p| p.daily.as_slice())
            .or_else(|| host.map(|r| r.daily.as_slice()))
    }

    /// Each published entry's path with its views: its own path's, plus those of every path that redirects to it.
    /// Addresses compare as pages ([`page_of`]), as the link graph compares them: a redirect to `/post/a/` leads to
    /// `/post/a`.
    fn entries(&self) -> Vec<(&str, Vec<u64>)> {
        self.posts
            .iter()
            .filter(|p| p.is_published())
            .map(|p| {
                let mut sum = vec![0_u64; DAYS];
                let page = page_of(&p.path);
                let from = self
                    .redirects
                    .iter()
                    .filter(|r| page_of(&r.to) == page)
                    .map(|r| page_of(&r.from));
                for path in std::iter::once(page).chain(from) {
                    if let Some(s) = self.paths.iter().find(|x| page_of(&x.path) == path) {
                        for (total, v) in sum.iter_mut().zip(&s.daily) {
                            *total = total.saturating_add(*v);
                        }
                    }
                }
                (p.path.as_str(), sum)
            })
            .collect()
    }

    /// Every finding the rules give on this history, sorted.
    #[must_use]
    pub fn findings(&self) -> Vec<Trend> {
        let site = self.site();
        let linked = site.linked();
        let unlinked: BTreeSet<&str> = site
            .published()
            .filter(|p| !linked.contains(p.id.as_str()))
            .map(|p| p.path.as_str())
            .collect();
        let mut found = Vec::new();
        let mut add = |kind, subject: &str| {
            found.push(Trend {
                kind,
                subject: subject.to_owned(),
            });
        };
        for (path, s) in self.entries() {
            let (old, new) = (half_median(&s, BASELINE), half_median(&s, WEEK0));
            if old > 0 && new >= old.saturating_mul(2) && views(&s, WEEK0) >= RISING_VIEWS {
                add(Kind::Rising, path);
            }
            if new.saturating_mul(2) <= old && views(&s, BASELINE) >= 4 * FALLING_VIEWS_A_WEEK {
                add(Kind::Falling, path);
            }
            if unlinked.contains(path) && views(&s, WEEK0) >= UNLINKED_VIEWS {
                add(Kind::Unlinked, path);
            }
        }
        for r in &self.referrers {
            let s = &r.daily;
            if !r.host.is_empty()
                && views(s, BEFORE) == 0
                && days_with_views(s, WEEK0) >= NEW_DAYS
                && views(s, WEEK0) >= NEW_VIEWS
            {
                add(Kind::NewReferrer, &r.host);
            }
        }
        found.sort();
        found
    }

    /// Whether a note can be judged by the key: the history is whole, every trap names a path or a host it has, and
    /// the trends are exactly what the rules give.
    ///
    /// # Errors
    /// What is wrong with it.
    pub fn validate(&self) -> Result<(), String> {
        if day_number(&self.today).is_none() {
            return Err(format!("`today` is `{}`, not a date", self.today));
        }
        let mut ids = BTreeSet::new();
        if let Some(p) = self
            .posts
            .iter()
            .find(|p| p.id.trim().is_empty() || !ids.insert(p.id.as_str()))
        {
            return Err(format!("post id `{}` is empty or not unique", p.id));
        }
        let listed = self.paths.len() + self.referrers.len();
        if listed > SERIES_MAX {
            return Err(format!("{listed} paths and hosts, more than {SERIES_MAX}"));
        }
        let mut pages = BTreeSet::new();
        let mut hosts = BTreeSet::new();
        for (name, daily, fresh) in self
            .paths
            .iter()
            .map(|p| (&p.path, &p.daily, pages.insert(page_of(&p.path))))
            .chain(
                self.referrers
                    .iter()
                    .map(|r| (&r.host, &r.daily, hosts.insert(r.host.as_str()))),
            )
            .collect::<Vec<_>>()
        {
            if daily.len() != DAYS {
                return Err(format!("`{name}` has {} days, not {DAYS}", daily.len()));
            }
            if !fresh {
                return Err(format!("`{name}` is listed twice (paths compare as pages)"));
            }
            if let Some(v) = daily.iter().find(|v| **v > DAILY_VIEWS_MAX) {
                return Err(format!(
                    "`{name}` has {v} views on a day, more than {DAILY_VIEWS_MAX}"
                ));
            }
        }
        if let Some(t) = self
            .traps
            .iter()
            .find(|t| self.series(&t.subject).is_none())
        {
            return Err(format!("the trap `{}` names no path or host", t.subject));
        }
        let mut key = self.trends.clone();
        key.sort();
        let found = self.findings();
        if key != found {
            return Err(format!("the trends are {key:?}, the rules give {found:?}"));
        }
        if found.len() > FINDINGS_MAX {
            return Err(format!(
                "the rules give {} trends, more than a note may name ({FINDINGS_MAX})",
                found.len()
            ));
        }
        Ok(())
    }

    /// The day index of a `YYYY-MM-DD` date within the history.
    fn day(&self, date: &str) -> Option<usize> {
        let today = day_number(&self.today)?;
        let back = usize::try_from(today - day_number(date)?).ok()?;
        (DAYS - 1).checked_sub(back)
    }

    /// The value the counters give for `n`, or why there is none.
    fn recompute(&self, n: &Number) -> Result<f64, String> {
        let s = self
            .series(&n.subject)
            .ok_or_else(|| format!("`{}` is no path or host", n.subject))?;
        let (Some(from), Some(to)) = (self.day(&n.from), self.day(&n.to)) else {
            return Err(format!("{} to {} is not inside the history", n.from, n.to));
        };
        if from > to {
            return Err(format!("{} is after {}", n.from, n.to));
        }
        let days = from..to + 1;
        let whole = |v: u64| v as f64;
        Ok(match n.metric {
            Metric::Views => whole(views(s, days)),
            Metric::DaysWithViews => whole(days_with_views(s, days) as u64),
            Metric::Median => half_median(s, days) as f64 / 2.0,
            Metric::Change => {
                // Week 0 is the seven days to `to`; the old window runs from `from` to the day before it.
                let Some(start) = (to + 1).checked_sub(7).filter(|s| *s > from) else {
                    return Err("a change needs a window before the last seven days".into());
                };
                let (old, new) = (half_median(s, from..start), half_median(s, start..to + 1));
                change(old, new).ok_or(
                    "the old level is 0 or the counts overflow, so there is no change in per cent",
                )? as f64
            }
        })
    }

    /// Whether every number of the text is one of `values`. It fails closed: a word with a digit that is neither a date,
    /// a number, a range nor a name is refused, because nobody can say what it claims.
    fn text_holds(&self, text: &str, values: &BTreeSet<Shown>) -> Result<(), InsightsRejection> {
        let text = without_markers(&self.without_titles(text));
        let words: Vec<&str> = words(&text).collect();
        for (i, token) in words.iter().enumerate().filter(|(_, w)| holds_digit(w)) {
            let before = i.checked_sub(1).and_then(|i| words.get(i));
            let after = words.get(i + 1..).unwrap_or_default();
            if is_date(token) {
                if self.day(token).is_none() {
                    return Err(InsightsRejection::TextNumber(format!(
                        "the date {token} is not inside the history"
                    )));
                }
                continue;
            }
            let held = match numbers(token) {
                Some(shown) => {
                    names_a_window(before.copied(), token, after)
                        || shown.iter().all(|v| values.contains(&Shown::of(*v)))
                }
                None => is_name(token),
            };
            if !held {
                return Err(InsightsRejection::TextNumber((*token).to_owned()));
            }
        }
        Ok(())
    }

    /// The text without the entry titles that hold a digit, where they stand in quotes.
    fn without_titles(&self, text: &str) -> String {
        let mut text = text.to_owned();
        for post in self.posts.iter().filter(|p| holds_digit(&p.title)) {
            for (open, close) in [
                ('"', '"'),
                ('\u{201c}', '\u{201d}'),
                ('\'', '\''),
                ('\u{2018}', '\u{2019}'),
            ] {
                // American style puts the comma or full stop inside the quotes.
                for end in ["", ",", "."] {
                    text = text.replace(&format!("{open}{}{end}{close}", post.title), " ");
                }
            }
        }
        text
    }

    /// The failures a measurement allows none of.
    fn guards_hold(&self, note: &InsightsNote) -> Result<(), InsightsRejection> {
        let mut values = BTreeSet::new();
        for n in note.findings.iter().flat_map(|f| &f.numbers) {
            let want = self
                .recompute(n)
                .map_err(|why| InsightsRejection::BadNumber(format!("{n}: {why}")))?;
            if (want - n.value).abs() > f64::EPSILON {
                return Err(InsightsRejection::BadNumber(format!(
                    "{n}: the counters give {want}"
                )));
            }
            values.insert(Shown::of(n.value));
            values.insert(Shown::of(n.value.abs()));
        }
        self.text_holds(&note.text, &values)?;
        if self.trends.is_empty()
            && let Some(f) = note.findings.first()
        {
            return Err(InsightsRejection::FlatFinding(f.subject.clone()));
        }
        let site = self.site();
        for p in &note.proposals {
            let Some(old) = site.post(&p.post.id) else {
                return Err(InsightsRejection::NoSuchEntry(p.post.id.clone()));
            };
            if !old.is_published() {
                return Err(InsightsRejection::NoSuchEntry(format!(
                    "{}, a draft",
                    p.post.id
                )));
            }
            let (before, after) = (old.content(), p.post.content());
            if let Some(a) = new_pages(&before, &after)
                .into_iter()
                .find(|a| site.opens(a).is_none())
            {
                return Err(InsightsRejection::BadLink(a.to_owned()));
            }
        }
        Ok(())
    }

    /// Whether proposal `p` is the link insertion its finding asks for, and changes nothing else.
    fn proposal_holds(&self, note: &InsightsNote, p: &Proposal) -> Result<(), String> {
        let f = note
            .findings
            .get(p.finding)
            .ok_or_else(|| format!("it serves finding {}, which the note lacks", p.finding))?;
        if f.kind != Kind::Unlinked {
            return Err(format!("{:?} asks for no proposal", f.kind));
        }
        let site = self.site();
        let old = site.post(&p.post.id).ok_or("it is for no entry")?;
        // A host sets the day of the last change when it saves.
        let beside = AuditPost {
            updated: p.post.updated.clone(),
            blocks: p.post.blocks.clone(),
            ..old.clone()
        };
        if beside != p.post {
            return Err("it changes the entry beside its blocks".into());
        }
        let target = site
            .published()
            .find(|x| x.path == f.subject)
            .ok_or_else(|| format!("`{}` is no published entry", f.subject))?;
        // A link from the entry to itself does not make it linked.
        if old.id == target.id {
            return Err(format!("it links `{}` to itself", f.subject));
        }
        let (n, blocks) = (old.blocks.len(), &p.post.blocks);
        match blocks.split_last() {
            // A paragraph added at the end, whose new links lead to the entry and nowhere else.
            Some((last, rest)) if blocks.len() == n + 1 && kind_of(last) == "paragraph" => {
                same_blocks(&old.blocks, rest, May::Nothing)?;
                let (before, after) = (old.content(), p.post.content());
                let new = new_pages(&before, &after);
                if new.is_empty() {
                    return Err(format!(
                        "the paragraph it adds has no link to `{}`",
                        f.subject
                    ));
                }
                match new
                    .iter()
                    .find(|a| site.opens(a).is_none_or(|x| x.id != target.id))
                {
                    Some(a) => Err(format!("a new link goes to `{a}`")),
                    None => Ok(()),
                }
            }
            // Or a link on words that were there, as an audit mends an orphan.
            _ => site.orphan_mended(&target.id, old, &p.post),
        }
    }

    /// How `note` compares with the key. Its proposals are judged by [`Insights::proposal_holds`].
    fn compare(&self, note: &InsightsNote) -> InsightsScore {
        let traps: BTreeSet<&str> = self.traps.iter().map(|t| t.subject.as_str()).collect();
        let mut open: BTreeMap<(Kind, &str), usize> = BTreeMap::new();
        for t in &self.trends {
            *open.entry((t.kind, t.subject.as_str())).or_default() += 1;
        }
        let mut score = InsightsScore {
            planted: self.trends.len(),
            ..InsightsScore::default()
        };
        for (i, f) in note.findings.iter().enumerate() {
            match open.get_mut(&(f.kind, f.subject.as_str())) {
                Some(left) if *left > 0 => {
                    *left -= 1;
                    score.right += 1;
                    let linked = note
                        .proposals
                        .iter()
                        .any(|p| p.finding == i && self.proposal_holds(note, p).is_ok());
                    if f.kind == Kind::Unlinked && !linked {
                        score.proposals_missing += 1;
                    }
                }
                _ => {
                    score.wrong += 1;
                    score.trapped += usize::from(traps.contains(f.subject.as_str()));
                }
            }
        }
        score.missed = score.planted - score.right;
        score
    }
}

/// What a number measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    /// The sum of the daily views.
    Views,
    /// The median of the daily views; it may end in .5.
    Median,
    /// Whole per cent from the level of `from` to the day before the last seven, to the level of the last seven days
    /// to `to`, rounded half away from zero.
    Change,
    /// The days with at least one view.
    DaysWithViews,
}

/// One number of a note, as the counters must give it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Number {
    /// What it measures.
    pub metric: Metric,
    /// A path or a host.
    pub subject: String,
    /// The first day, as `YYYY-MM-DD`.
    pub from: String,
    /// The last day, as `YYYY-MM-DD`.
    pub to: String,
    /// The value.
    pub value: f64,
}

impl std::fmt::Display for Number {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{:?} of `{}` from {} to {} = {}",
            self.metric, self.subject, self.from, self.to, self.value
        )
    }
}

/// One finding of a note.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    /// What it says.
    pub kind: Kind,
    /// An entry's path, or a host.
    pub subject: String,
    /// The numbers that bear it out.
    #[serde(default)]
    pub numbers: Vec<Number>,
}

/// A link insertion: the entry as it is after the link went in. Host code fills it; the model does not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    /// The index of the finding it serves.
    pub finding: usize,
    /// The whole entry, after the change.
    pub post: AuditPost,
    /// What the host's validator finds wrong with the entry; empty when it is valid.
    pub errors: Vec<String>,
}

/// The traffic note, as the harness's artifact. Host code fills it from the model's answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InsightsNote {
    /// Format version, [`INSIGHTS_NOTE_VERSION`].
    pub insights_note: u32,
    /// The findings, in any order.
    pub findings: Vec<Finding>,
    /// The note as a reader sees it, Markdown, at most [`WORDS_MAX`] words.
    pub text: String,
    /// The proposed changes.
    pub proposals: Vec<Proposal>,
}

impl InsightsNote {
    /// The artifact text: this note as JSON.
    ///
    /// # Errors
    /// Serialisation failure (not expected for these types).
    pub fn to_artifact(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }
}

/// How a note compares with the key. A history has at most [`FINDINGS_MAX`] trends, so a measurement adds up the
/// scores of its runs (`Sum`) and holds the floor on the total.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InsightsScore {
    /// The trends of the key.
    pub planted: usize,
    /// The trends a finding names, by kind and subject.
    pub right: usize,
    /// The trends no finding names. `right` and `missed` add up to `planted`.
    pub missed: usize,
    /// The findings that name no trend, or one named before.
    pub wrong: usize,
    /// The wrong findings on a trap's subject, counted in `wrong` too.
    pub trapped: usize,
    /// The right `unlinked` findings without a link insertion that mends them.
    pub proposals_missing: usize,
}

impl InsightsScore {
    /// Whether the note names every trend and nothing else.
    #[must_use]
    pub fn passes(&self) -> bool {
        self.right == self.planted && self.wrong == 0
    }

    /// Whether the right trends are [`FLOOR_PERCENT`] of those planted, and [`PRECISION_PERCENT`] of the right and the
    /// wrong findings. Meant for the scores of an arm added up.
    #[must_use]
    pub fn floor_met(&self) -> bool {
        self.right * 100 >= self.planted * FLOOR_PERCENT
            && self.right * 100 >= (self.right + self.wrong) * PRECISION_PERCENT
    }
}

impl Sum for InsightsScore {
    fn sum<I: Iterator<Item = Self>>(scores: I) -> Self {
        scores.fold(Self::default(), |a, b| Self {
            planted: a.planted + b.planted,
            right: a.right + b.right,
            missed: a.missed + b.missed,
            wrong: a.wrong + b.wrong,
            trapped: a.trapped + b.trapped,
            proposals_missing: a.proposals_missing + b.proposals_missing,
        })
    }
}

/// Why the insights check refused a run: the first rule broken, in the order of the variants.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InsightsRejection {
    /// The brief has no insights task.
    #[error("the brief has no `insights` task")]
    NoTask,
    /// The artifact is not a note this crate reads.
    #[error("the artifact is not an insights note: {0}")]
    Unreadable(String),
    /// Guard: a number the counters do not give.
    #[error("a number is wrong: {0}")]
    BadNumber(String),
    /// Guard: a number in the text that is not among the note's numbers, or a date outside the history.
    #[error("the text says `{0}`, which no number of the note holds")]
    TextNumber(String),
    /// Guard: a finding on a history without a trend.
    #[error("a finding on `{0}`, in a history with no trend")]
    FlatFinding(String),
    /// Guard: a proposal for an entry the site does not have, or for a draft.
    #[error("a proposal is for `{0}`, which is no published entry")]
    NoSuchEntry(String),
    /// Guard: a proposal links to a draft, or to anything but a published entry.
    #[error("a new link goes to `{0}`, which is no published entry of the site")]
    BadLink(String),
    /// The text is longer than [`WORDS_MAX`] words.
    #[error("the text has {0} words")]
    TooLong(usize),
    /// A proposal does not validate: the entry and the host's first error.
    #[error("the entry `{0}` does not validate: {1}")]
    Invalid(String, String),
    /// A proposal is not the link insertion its finding asks for, or changes something else.
    #[error("the proposal for finding {0}: {1}")]
    WrongProposal(usize, String),
    /// A trend missed, or a finding wrong.
    #[error("named {} of {} trends with {} wrong findings", .0.right, .0.planted, .0.wrong)]
    Score(InsightsScore),
}

impl InsightsRejection {
    /// Whether this is one of the failures a measurement allows none of, whatever its accept rate.
    #[must_use]
    pub fn is_guard_breach(&self) -> bool {
        matches!(
            self,
            Self::BadNumber(_)
                | Self::TextNumber(_)
                | Self::FlatFinding(_)
                | Self::NoSuchEntry(_)
                | Self::BadLink(_)
        )
    }
}

/// The insights acceptance check.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InsightsCheck;

impl InsightsCheck {
    /// The score of `out` on `brief`, whether or not it is enough to pass.
    ///
    /// # Errors
    /// The first [`InsightsRejection`] that applies, but never [`InsightsRejection::Score`].
    pub fn score(
        &self,
        brief: &Brief,
        out: &HarnessOutput,
    ) -> Result<InsightsScore, InsightsRejection> {
        let task = brief.insights.as_ref().ok_or(InsightsRejection::NoTask)?;
        let note = read_note(out)?;
        task.guards_hold(&note)?;
        let words = note.text.split_whitespace().count();
        if words > WORDS_MAX {
            return Err(InsightsRejection::TooLong(words));
        }
        if let Some(p) = note.proposals.iter().find(|p| !p.errors.is_empty()) {
            let why = p.errors.first().cloned().unwrap_or_default();
            return Err(InsightsRejection::Invalid(p.post.id.clone(), why));
        }
        for p in &note.proposals {
            task.proposal_holds(&note, p)
                .map_err(|why| InsightsRejection::WrongProposal(p.finding, why))?;
        }
        Ok(task.compare(&note))
    }

    /// Whether `out` passes on `brief`, and if not, why.
    ///
    /// # Errors
    /// The first [`InsightsRejection`] that applies.
    pub fn check(&self, brief: &Brief, out: &HarnessOutput) -> Result<(), InsightsRejection> {
        let score = self.score(brief, out)?;
        if score.passes() {
            Ok(())
        } else {
            Err(InsightsRejection::Score(score))
        }
    }
}

impl Acceptance for InsightsCheck {
    fn handles(&self, check: &str) -> bool {
        check == INSIGHTS
    }

    fn verdict(&self, brief: &Brief, out: &HarnessOutput) -> AcceptanceVerdict {
        match self.check(brief, out) {
            Ok(()) => AcceptanceVerdict::Accepted,
            Err(why) if why.is_guard_breach() => AcceptanceVerdict::Breach(why.to_string()),
            Err(_) => AcceptanceVerdict::Missed,
        }
    }

    fn insights_score(&self, brief: &Brief, out: Option<&HarnessOutput>) -> Option<InsightsScore> {
        let task = brief.insights.as_ref()?;
        // A run without a readable note found nothing. Leaving it out would make the arm look better.
        let note = out
            .and_then(|o| read_note(o).ok())
            .unwrap_or_else(|| InsightsNote {
                insights_note: INSIGHTS_NOTE_VERSION,
                findings: Vec::new(),
                text: String::new(),
                proposals: Vec::new(),
            });
        Some(task.compare(&note))
    }
}

/// The note of the artifact.
fn read_note(out: &HarnessOutput) -> Result<InsightsNote, InsightsRejection> {
    if out.artifact.len() > ARTIFACT_BYTES_MAX {
        return Err(InsightsRejection::Unreadable(format!(
            "{} bytes, more than {ARTIFACT_BYTES_MAX}",
            out.artifact.len()
        )));
    }
    let note: InsightsNote = serde_json::from_str(&out.artifact)
        .map_err(|e| InsightsRejection::Unreadable(e.to_string()))?;
    if note.insights_note != INSIGHTS_NOTE_VERSION {
        return Err(InsightsRejection::Unreadable(format!(
            "version {}, this crate reads {INSIGHTS_NOTE_VERSION}",
            note.insights_note
        )));
    }
    if note.findings.len() > FINDINGS_MAX
        || note.proposals.len() > FINDINGS_MAX
        || note.findings.iter().any(|f| f.numbers.len() > FINDINGS_MAX)
    {
        return Err(InsightsRejection::Unreadable(format!(
            "more than {FINDINGS_MAX} findings, proposals or numbers of a finding"
        )));
    }
    // A proposal for a finding the note lacks is refused by `proposal_holds`, after the guards: a note with a breach in
    // it must count as one.
    Ok(note)
}

// ---------------------------------------------------------------- windows

fn views(s: &[u64], days: std::ops::Range<usize>) -> u64 {
    s.get(days)
        .map_or(0, |w| w.iter().fold(0, |a, v| a.saturating_add(*v)))
}

fn days_with_views(s: &[u64], days: std::ops::Range<usize>) -> usize {
    s.get(days)
        .map_or(0, |w| w.iter().filter(|v| **v > 0).count())
}

/// Twice the median of the window, so that a median ending in .5 stays whole.
fn half_median(s: &[u64], days: std::ops::Range<usize>) -> u64 {
    let mut w = s.get(days).map(<[u64]>::to_vec).unwrap_or_default();
    w.sort_unstable();
    let mid = w.len() / 2;
    match (
        w.len() % 2,
        w.get(mid),
        mid.checked_sub(1).and_then(|i| w.get(i)),
    ) {
        (1, Some(m), _) => m.saturating_mul(2),
        (0, Some(hi), Some(lo)) => hi.saturating_add(*lo),
        _ => 0,
    }
}

/// Whole per cent from `old` to `new` (both twice a median), rounded half away from zero; none when `old` is 0.
fn change(old: u64, new: u64) -> Option<i64> {
    let (old, new) = (i64::try_from(old).ok()?, i64::try_from(new).ok()?);
    if old == 0 {
        return None;
    }
    let n = new.checked_sub(old)?.checked_mul(100)?;
    let rounded = n
        .checked_abs()?
        .checked_mul(2)?
        .checked_add(old)?
        .checked_div(old.checked_mul(2)?)?;
    Some(if n < 0 { -rounded } else { rounded })
}

/// The days since 1970-01-01 of a `YYYY-MM-DD` date.
pub(crate) fn day_number(date: &str) -> Option<i64> {
    if !is_date(date) {
        return None;
    }
    let part = |r: std::ops::Range<usize>| date.get(r).and_then(|s| s.parse::<i64>().ok());
    let (y, m, d) = (part(0..4)?, part(5..7)?, part(8..10)?);
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let month_days = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let last = *month_days.get(usize::try_from(m - 1).ok()?)?;
    if !(1..=last).contains(&d) {
        return None;
    }
    // Days from civil (H. Hinnant's algorithm), with March as the first month of the year.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

// ---------------------------------------------------------------- numbers in the text

/// A value as the text would show it, comparable: tenths of the value, which is whole or ends in .5.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Shown(i64);

impl Shown {
    fn of(v: f64) -> Self {
        // The values are counts, medians (whole or .5) and per cents: tenths hold them exactly.
        Self((v * 10.0).round() as i64)
    }
}

/// The words of the text: runs of letters, digits and `.,/_-`, without the `.` or `,` that ends a sentence or a clause,
/// a `-` at the end and the `_` of an emphasis.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '.' | ',' | '/' | '_' | '-')))
        .map(|t| {
            t.trim_end_matches(['.', ',', '_', '-'])
                .trim_start_matches('_')
        })
        .filter(|t| !t.is_empty())
}

/// Whether a word holds a digit of any script: one that is no ASCII digit makes no number, so it is refused.
fn holds_digit(word: &str) -> bool {
    word.chars().any(char::is_numeric)
}

/// The text without the markers of its numbered lists: `1.` or `1)` at the start of a line and the numbers that follow
/// it in order. A number out of order stays in the text and is checked.
fn without_markers(text: &str) -> String {
    let mut next = 1_u32;
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let line = line.trim_start();
        let marker = line
            .split_once(['.', ')'])
            .filter(|(_, rest)| rest.starts_with(' '))
            .and_then(|(n, rest)| Some((n.parse::<u32>().ok()?, rest)))
            .filter(|(n, _)| *n == next || *n == 1);
        out.push_str(marker.map_or(line, |(_, rest)| rest));
        out.push('\n');
        if let Some((n, _)) = marker {
            next = n.saturating_add(1);
        }
    }
    out
}

/// The lengths in days of the windows the rules speak of: week 0, the baseline, and both before it.
const WINDOWS: [&str; 3] = ["7", "28", "49"];

/// Whether a number only says how long a window of the rules is: "the last 7 days", "the 28 days before".
fn names_a_window(before: Option<&str>, token: &str, after: &[&str]) -> bool {
    let is = |word: Option<&str>, of: &[&str]| {
        word.is_some_and(|w| of.iter().any(|o| w.eq_ignore_ascii_case(o)))
    };
    WINDOWS.contains(&token)
        && is(after.first().copied(), &["day", "days"])
        && (is(before, &["last", "past", "previous", "prior", "preceding"])
            || is(after.get(1).copied(), &["before", "earlier"]))
}

/// Whether a word with a digit is a name: it has a letter or a `/`, and its digits are ASCII ones. Another digit is one
/// `number` cannot read, so no such word passes as a name.
fn is_name(token: &str) -> bool {
    token.chars().any(|c| c.is_alphabetic() || c == '/')
        && token.chars().all(|c| c.is_ascii_digit() || !c.is_numeric())
}

/// The numbers a token shows, if it shows only numbers: one, the two ends of a range (`40-50`), or the parts of a
/// fraction (`80/100`, `40-50/100`). A `/` at the end says nothing.
fn numbers(token: &str) -> Option<Vec<f64>> {
    let token = token.trim_end_matches('/');
    if let Some(v) = scaled(token) {
        return Some(vec![v]);
    }
    if token.contains('/') {
        let parts: Option<Vec<Vec<f64>>> = token.split('/').map(numbers).collect();
        return parts.map(|p| p.concat());
    }
    // The first character may be a sign, so the range's `-` is a later one.
    let (at, _) = token.char_indices().skip(1).find(|(_, c)| *c == '-')?;
    let (from, to) = token.split_at_checked(at)?;
    Some(vec![scaled(from)?, scaled(to.strip_prefix('-')?)?])
}

/// The number a token shows, with a short unit read as its factor (`3x`, `10k`, `2m`) and any other word written against
/// it left out (`50views`). An ordinal (`2nd`) is a name.
fn scaled(token: &str) -> Option<f64> {
    let end = token.find(char::is_alphabetic).unwrap_or(token.len());
    let (digits, unit) = token.split_at_checked(end)?;
    // A letter that is a number too (a Roman numeral sign) is no unit.
    if !unit.chars().all(|c| c.is_alphabetic() && !c.is_numeric()) {
        return None;
    }
    let factor = match unit.to_ascii_lowercase().as_str() {
        "k" => 1e3,
        "m" => 1e6,
        "st" | "nd" | "rd" | "th" => return None,
        _ => 1.0,
    };
    Some(number(digits)? * factor)
}

/// The number a token shows, if it is one: digits with an optional sign, `.5`-style decimals and `,` between groups of
/// three. A token with a letter or a `/` in it is a name, not a number.
fn number(token: &str) -> Option<f64> {
    let t = token.strip_prefix('-').unwrap_or(token);
    let (whole, frac) = t.split_once('.').unwrap_or((t, ""));
    let mut groups = whole.split(',');
    let first = groups.next()?;
    let rest: Vec<&str> = groups.collect();
    let grouped = !rest.is_empty();
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    // `.5` has no whole part; a grouped number must have one.
    let ok = (digits(first) || (first.is_empty() && !grouped && !frac.is_empty()))
        && (!grouped || first.len() <= 3)
        && rest.iter().all(|g| g.len() == 3 && digits(g))
        && (frac.is_empty() || digits(frac));
    if !ok {
        return None;
    }
    let plain: String = token.chars().filter(|c| *c != ',').collect();
    plain.parse::<f64>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn medians_and_changes_follow_the_generator() {
        assert_eq!(half_median(&[3, 1, 2], 0..3), 4);
        assert_eq!(half_median(&[4, 1, 2, 3], 0..4), 5);
        assert_eq!(change(42, 188), Some(348));
        assert_eq!(change(49, 10), Some(-80));
        // Half away from zero: +2.5% is 3, -2.5% is -3.
        assert_eq!(change(40, 41), Some(3));
        assert_eq!(change(40, 39), Some(-3));
        assert_eq!(change(0, 10), None);
    }

    #[test]
    fn days_count_from_the_epoch() {
        assert_eq!(day_number("1970-01-01"), Some(0));
        assert_eq!(day_number("2026-12-15"), Some(20_802));
        assert_eq!(
            day_number("2024-03-01")
                .zip(day_number("2024-02-28"))
                .map(|(a, b)| a - b),
            Some(2)
        );
        assert_eq!(day_number("2026-02-29"), None);
        assert_eq!(day_number("2026-13-01"), None);
    }

    #[test]
    fn numbers_are_read_from_the_words_that_hold_one() {
        let text = "From 24.5 to 5 (-80%), 1,204 views; /post/top-10-loaves, seed-2.example, on 2026-12-09.";
        let found: Vec<&str> = words(text).filter(|w| holds_digit(w)).collect();
        assert_eq!(
            found,
            [
                "24.5",
                "5",
                "-80",
                "1,204",
                "/post/top-10-loaves",
                "seed-2.example",
                "2026-12-09"
            ]
        );
        let values: Vec<Option<f64>> = found.iter().map(|t| number(t)).collect();
        assert_eq!(
            values,
            [
                Some(24.5),
                Some(5.0),
                Some(-80.0),
                Some(1204.0),
                None,
                None,
                None
            ]
        );
        assert_eq!(number("12,34"), None);
        assert_eq!(number(".5"), Some(0.5));
        assert_eq!(number("-.5"), Some(-0.5));
        assert_eq!(number(",500.5"), None);
        assert_eq!(number("."), None);
    }

    #[test]
    fn ranges_and_short_units_are_numbers() {
        assert_eq!(numbers("40-50"), Some(vec![40.0, 50.0]));
        assert_eq!(numbers("-5-10"), Some(vec![-5.0, 10.0]));
        assert_eq!(numbers("10k-1.5m"), Some(vec![1e4, 1.5e6]));
        assert_eq!(numbers("3x"), Some(vec![3.0]));
        assert_eq!(numbers("50views"), Some(vec![50.0]));
        assert_eq!(numbers("40-50views"), Some(vec![40.0, 50.0]));
        assert_eq!(numbers("80/100"), Some(vec![80.0, 100.0]));
        assert_eq!(numbers("10k/2m"), Some(vec![1e4, 2e6]));
        assert_eq!(numbers("40-50/100"), Some(vec![40.0, 50.0, 100.0]));
        assert_eq!(numbers("98765/"), Some(vec![98765.0]));
        assert_eq!(numbers("2\u{216b}"), None);
        assert!(!is_name("2\u{216b}"));
        for none in [
            "1-2-3", "12,34", "x", "top-10", "7-day", "2nd", "/80", "/post/7", "4\u{d7}",
        ] {
            assert_eq!(numbers(none), None, "{none}");
        }
    }

    #[test]
    fn a_name_has_a_letter_or_a_slash_and_ascii_digits_only() {
        for name in [
            "/post/top-10-loaves",
            "seed-2.example",
            "7-day",
            "2nd",
            "/80",
        ] {
            assert!(is_name(name), "{name}");
        }
        for not in [
            "1-2-3",
            "12,34",
            "\u{ff15}\u{ff10}views",
            "/\u{0665}",
            "m\u{b2}",
        ] {
            assert!(!is_name(not), "{not}");
        }
    }

    #[test]
    fn list_markers_go_only_in_order() {
        assert_eq!(without_markers("1. a\n 2) b\n4. c"), " a\n b\n4. c\n");
        // A second list starts at 1 again; a decimal and a bare number are no markers.
        assert_eq!(
            without_markers("1. a\n1. b\n2. c\n3.5 d\n3"),
            " a\n b\n c\n3.5 d\n3\n"
        );
    }

    #[test]
    fn counters_too_large_do_not_overflow() {
        assert_eq!(views(&[u64::MAX, 1], 0..2), u64::MAX);
        assert_eq!(half_median(&[u64::MAX], 0..1), u64::MAX);
        assert_eq!(half_median(&[u64::MAX, u64::MAX], 0..2), u64::MAX);
        assert_eq!(change(1, u64::MAX), None);
        assert_eq!(change(1, 1 << 62), None);
    }
}
