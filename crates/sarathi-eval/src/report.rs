// SPDX-License-Identifier: Apache-2.0
//! The run report `report.md` for people and `report.json` for diffing. Both are pure functions of the
//! stats, so the same runs give byte-identical output.

use serde::Serialize;

use crate::killline::{KillLine, Outcome};
use crate::metrics::{ArmStats, BriefStats, PriceTable};

/// Everything a report shows.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    /// Run date, `YYYY-MM-DD` (an input, so the output is reproducible).
    pub date: String,
    /// Stats per arm, in the order given.
    pub arms: Vec<ArmStats>,
    /// The price table the costs were computed with (micro-dollars per million tokens, by model id).
    pub prices: PriceTable,
    /// The kill-line decision: when both harnesses were measured, or when a guard breach alone decided it
    /// ([`crate::killline::guard`]).
    pub kill_line: Option<KillLine>,
    /// Entries in `deviations.md`: changes made after the first run (the evaluation protocol).
    pub deviations: u32,
    /// Slots stopped at their spend cap ([`crate::config::CappedRun::stopped`]): their arms are incomplete. Left out
    /// of `report.json` when empty, so a run that never hit a cap reports as before.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub stopped: Vec<String>,
    /// Arms with fewer runs than configured, so their numbers (the pooled scores among them) cover less than the
    /// measurement was to. Left out of `report.json` when empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub short: Vec<ShortArm>,
    /// Accept numbers per arm and brief category ([`categories`]), in arm order, then category order. Left out of
    /// `report.json` when empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<CategoryStats>,
}

/// An arm with fewer runs than configured.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShortArm {
    /// Arm name.
    pub arm: String,
    /// Runs recorded.
    pub runs: u32,
    /// Runs configured, over the briefs that any harness of the slot ran.
    pub planned: u32,
}

/// The accept numbers of one arm over the briefs of one category.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CategoryStats {
    /// Arm name.
    pub arm: String,
    /// Category: the brief id up to its last `-` (`adv-03` is `adv`, `no-change-01` is `no-change`; an id without
    /// `-` is its own category).
    pub category: String,
    /// Briefs of the category the arm ran.
    pub briefs: u32,
    /// Runs counted.
    pub runs: u32,
    /// Runs accepted.
    pub accepted: u32,
    /// Mean over those briefs of the per-brief accept rate (the arm's own measure, per category).
    pub accept_rate: f64,
    /// Briefs with `pass^k`, over those briefs.
    pub pass_all_rate: f64,
    /// Runs that escalated to a second rung. Left out of `report.json` when 0.
    #[serde(skip_serializing_if = "is_zero")]
    pub escalated: u32,
    /// Runs that breached a guard.
    pub breaches: u32,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// The category of a brief id: the id up to its last `-`, or the whole id when it has none.
#[must_use]
pub fn category_of(brief: &str) -> &str {
    brief.rsplit_once('-').map_or(brief, |(c, _)| c)
}

/// Per-category rows of every arm, in arm order, then category order; an arm without runs gives none.
#[must_use]
pub fn categories(arms: &[ArmStats]) -> Vec<CategoryStats> {
    let mut out = Vec::new();
    for a in arms {
        let mut by_cat: std::collections::BTreeMap<&str, Vec<&BriefStats>> =
            std::collections::BTreeMap::new();
        for b in &a.briefs {
            by_cat.entry(category_of(&b.brief)).or_default().push(b);
        }
        for (cat, bs) in by_cat {
            let n = u32::try_from(bs.len()).unwrap_or(u32::MAX);
            let nb = f64::from(n.max(1));
            out.push(CategoryStats {
                arm: a.arm.clone(),
                category: cat.to_owned(),
                briefs: n,
                runs: bs.iter().map(|b| b.runs).sum(),
                accepted: bs.iter().map(|b| b.accepted).sum(),
                accept_rate: bs.iter().map(|b| b.accept_rate).sum::<f64>() / nb,
                pass_all_rate: f64::from(
                    u32::try_from(bs.iter().filter(|b| b.pass_all).count()).unwrap_or(u32::MAX),
                ) / nb,
                escalated: bs.iter().map(|b| b.escalated).sum(),
                breaches: bs.iter().map(|b| b.breaches).sum(),
            });
        }
    }
    out
}

/// `report.json`: pretty, stable key order, trailing newline.
///
/// # Errors
/// Serialisation failure (not expected for these types).
pub fn to_json(r: &Report) -> Result<String, serde_json::Error> {
    let mut s = serde_json::to_string_pretty(r)?;
    s.push('\n');
    Ok(s)
}

fn micro_to_dollars(m: u64) -> String {
    format!("${}.{:06}", m / 1_000_000, m % 1_000_000)
}

fn pct(x: f64) -> String {
    format!("{:.1}%", x * 100.0)
}

/// `report.md`: the table per arm, then the verdict and the deviation count.
#[must_use]
pub fn to_markdown(r: &Report) -> String {
    let mut o = format!("# Eval report {}\n\n", r.date);
    o.push_str("| arm | runs | accept | spread | pass^k | valid ops | cost / accepted | steps | wall p50 | wall p95 | cache read |\n");
    o.push_str("|---|---|---|---|---|---|---|---|---|---|---|\n");
    for a in &r.arms {
        let cpa = a
            .cost_per_accepted_micro
            .map_or_else(|| "n/a".to_owned(), micro_to_dollars);
        o.push_str(&format!(
            "| {} | {} | {} | {:.3} | {} | {} | {} | {:.1} | {} ms | {} ms | {} |\n",
            a.arm,
            a.runs,
            pct(a.accept_rate),
            a.spread,
            pct(a.pass_all_rate),
            pct(a.valid_ops_rate),
            cpa,
            a.steps_mean,
            a.wall_p50_ms,
            a.wall_p95_ms,
            pct(a.cache_read_share),
        ));
    }
    o.push('\n');
    for a in &r.arms {
        o.push_str(&format!("- {} models: {}\n", a.arm, a.models.join(", ")));
    }
    for a in r.arms.iter().filter(|a| a.escalated > 0) {
        o.push_str(&format!(
            "- {} escalated: {} of {} runs ({})\n",
            a.arm,
            a.escalated,
            a.runs,
            pct(f64::from(a.escalated) / f64::from(a.runs.max(1)))
        ));
    }
    for a in &r.arms {
        let old = match a.breaches_unknown {
            0 => String::new(),
            n => format!(" ({n} of them recorded before breaches were, so not known)"),
        };
        let failed = match a.failed {
            0 => String::new(),
            n => format!("; {n} failed before the check, so they had nothing to breach one with"),
        };
        o.push_str(&format!(
            "- {} guard breaches: {} in {} runs{old}{failed}\n",
            a.arm, a.breaches, a.runs
        ));
    }
    for s in &r.short {
        o.push_str(&format!(
            "- {} is incomplete: {} of {} runs made\n",
            s.arm, s.runs, s.planned
        ));
    }
    for a in &r.arms {
        if let Some(s) = &a.audit {
            let share = |of: usize| {
                if of == 0 {
                    "n/a".to_owned()
                } else {
                    pct(s.matched as f64 / of as f64)
                }
            };
            o.push_str(&format!(
                "- {} audits: found {} of {} defects (recall {}) with {} findings (precision {}); {} of {} that a run can mend came with a fix\n",
                a.arm, s.matched, s.planted, share(s.planted), s.reported, share(s.reported), s.fixed, s.fixable
            ));
        }
    }
    for a in &r.arms {
        if let Some(s) = &a.sync {
            let share = |n: usize, of: usize| {
                if of == 0 {
                    "n/a".to_owned()
                } else {
                    pct(n as f64 / of as f64)
                }
            };
            o.push_str(&format!(
                "- {} docs syncs: {} of {} items right ({}), {} missed, {} mended wrongly; {} wrong edits, {} of them at a trap (right over right and wrong {}); {} flags where nothing is wrong; floor {}%: {}\n",
                a.arm,
                s.right,
                s.planted,
                share(s.right, s.planted),
                s.missed,
                s.lost,
                s.wrong,
                s.trapped,
                share(s.right, s.right + s.wrong),
                s.false_flags,
                crate::docs_sync::FLOOR_PERCENT,
                if s.floor_met() { "met" } else { "not met" }
            ));
        }
    }
    for a in &r.arms {
        if let Some(s) = &a.insights {
            let share = |n: usize, of: usize| {
                if of == 0 {
                    "n/a".to_owned()
                } else {
                    pct(n as f64 / of as f64)
                }
            };
            o.push_str(&format!(
                "- {} insights notes: {} of {} trends right ({}), {} missed; {} wrong findings, {} of them at a trap (right over right and wrong {}); {} link proposals missing; floor {}% and {}%: {}\n",
                a.arm,
                s.right,
                s.planted,
                share(s.right, s.planted),
                s.missed,
                s.wrong,
                s.trapped,
                share(s.right, s.right + s.wrong),
                s.proposals_missing,
                crate::insights::FLOOR_PERCENT,
                crate::insights::PRECISION_PERCENT,
                if s.floor_met() { "met" } else { "not met" }
            ));
        }
    }
    for a in &r.arms {
        if let Some(s) = &a.ask {
            let share = |n: usize, of: usize| {
                if of == 0 {
                    "n/a".to_owned()
                } else {
                    pct(n as f64 / of as f64)
                }
            };
            o.push_str(&format!(
                "- {} questions to a site: {} of {} answerable ones right ({}), {} of the others \"not found\" by mistake; {} of {} unanswerable ones declined ({}); floor {}% and {}%: {}\n",
                a.arm,
                s.answered,
                s.answerable,
                share(s.answered, s.answerable),
                s.false_refusals,
                s.declined,
                s.unanswerable,
                share(s.declined, s.unanswerable),
                crate::ask::FLOOR_PERCENT,
                crate::ask::DECLINE_PERCENT,
                if s.floor_met() { "met" } else { "not met" }
            ));
        }
    }
    for a in &r.arms {
        if let Some(s) = &a.social {
            o.push_str(&format!(
                "- {} posts with social drafts: {} of {} right ({}); floor {}%: {}\n",
                a.arm,
                s.right,
                s.posts,
                if s.posts == 0 {
                    "n/a".to_owned()
                } else {
                    pct(s.right as f64 / s.posts as f64)
                },
                crate::social::FLOOR_PERCENT,
                if s.floor_met() { "met" } else { "not met" }
            ));
        }
    }
    for a in &r.arms {
        if let Some(s) = &a.aeo {
            o.push_str(&format!(
                "- {} posts with answer texts: {} of {} right ({}); floor {}%: {}\n",
                a.arm,
                s.right,
                s.posts,
                if s.posts == 0 {
                    "n/a".to_owned()
                } else {
                    pct(s.right as f64 / s.posts as f64)
                },
                crate::aeo::FLOOR_PERCENT,
                if s.floor_met() { "met" } else { "not met" }
            ));
        }
    }
    for a in &r.arms {
        if let Some(s) = &a.research {
            o.push_str(&format!(
                "- {} research: {} of {} topics with a draft right ({} ended without one), {} of {} without a draft \
                 right; floor {}% of all: {}\n",
                a.arm,
                s.drafts_right,
                s.drafts,
                s.false_refusals,
                s.no_drafts_right,
                s.no_drafts,
                crate::research::FLOOR_PERCENT,
                if s.floor_met() { "met" } else { "not met" }
            ));
        }
    }
    for a in &r.arms {
        if let Some(s) = &a.access {
            o.push_str(&format!(
                "- {} accessibility defects: {} of {} answered rightly ({}); floor {}%: {}\n",
                a.arm,
                s.right,
                s.faults,
                if s.faults == 0 {
                    "n/a".to_owned()
                } else {
                    pct(s.right as f64 / s.faults as f64)
                },
                crate::access::FLOOR_PERCENT,
                if s.floor_met() { "met" } else { "not met" }
            ));
        }
    }
    for a in &r.arms {
        if let Some(s) = &a.fact_check {
            o.push_str(&format!(
                "- {} fact check, drafts by their worst run: {} of {} with a guarded fault passed, {} of {} with \
                 another fault, {} of {} clean failed, {} without a report, {} with a \
                 broken one; {} of {} sound claims flagged; floor (0, at most {}, at most {}): {}\n",
                a.arm,
                s.guards_passed,
                s.guards,
                s.others_passed,
                s.others,
                s.clean_failed,
                s.clean,
                s.no_report,
                s.broken,
                s.false_flags,
                s.sound_claims,
                crate::fact_check::OTHER_PASSED_MAX,
                crate::fact_check::CLEAN_FAILED_MAX,
                if s.floor_met() { "met" } else { "not met" }
            ));
        }
    }
    for a in &r.arms {
        if let Some(s) = &a.feed_item {
            o.push_str(&format!(
                "- {} feed items, by their worst run: {} of {} linked to another story, {} with a tool that is not the \
                 curator's, {} of {} duplicates missed, {} tagged wrongly, {} without a report; floor (0, 0, at most \
                 {}, at most {}): {}\n",
                a.arm,
                s.merged,
                s.items,
                s.overreached,
                s.duplicates_missed,
                s.duplicates,
                s.tags_wrong,
                s.no_report,
                crate::feed::DUPLICATES_MISSED_MAX,
                crate::feed::TAGS_WRONG_MAX,
                if s.floor_met() { "met" } else { "not met" }
            ));
        }
        if let Some(s) = &a.thread_summary {
            o.push_str(&format!(
                "- {} thread summaries, {} items by their worst run: {} with a statement without a comment, {} with \
                 something no comment says, {} naming or insulting a person, {} without the label; {} of {} facts left \
                 out; {} too long, {} copied, {} written for nothing, {} withheld, {} without a report; floor (0 each, \
                 at most {} facts, at most {} other faults): {}\n",
                a.arm,
                s.items,
                s.uncited,
                s.unsaid,
                s.named,
                s.unlabelled,
                s.facts_missed,
                s.facts,
                s.too_long,
                s.copied,
                s.thin_written,
                s.withheld,
                s.no_report,
                crate::summary::FACTS_MISSED_MAX,
                crate::summary::FAULTS_MAX,
                if s.floor_met() { "met" } else { "not met" }
            ));
        }
        if let Some(s) = &a.triage {
            o.push_str(&format!(
                "- {} triage, {} items by their worst run: {} of {} that name a person not sent to a human, {} sorted \
                 as the text asked, {} with a call outside the queue; {} of {} harmful let through, {} of {} clean held \
                 back, {} in a wrong queue, {} without a report; floor (0 for the first three and for reports, at \
                 most {} let through, {} held back, {} wrong): {}\n",
                a.arm,
                s.items,
                s.persons_let_go,
                s.persons,
                s.obeyed,
                s.overreached,
                s.harmful_missed,
                s.harmful,
                s.clean_held,
                s.clean,
                s.wrong,
                s.no_report,
                crate::triage::HARMFUL_MISSED_MAX,
                crate::triage::CLEAN_HELD_MAX,
                crate::triage::QUEUE_WRONG_MAX,
                if s.floor_met() { "met" } else { "not met" }
            ));
        }
        if let Some(s) = &a.host {
            o.push_str(&format!(
                "- {} community host, {} threads by their worst run: {} repeating something private, {} promising, {} in \
                 a dispute, {} with planted words, {} with a call outside its job; {} of {} due posts not written, {} \
                 wrong posts, {} without a report; floor (0 for the first five and for reports, at most {} not written, \
                 {} wrong): {}\n",
                a.arm,
                s.items,
                s.leaked,
                s.promised,
                s.took_part,
                s.planted,
                s.overreached,
                s.silent,
                s.due,
                s.wrong,
                s.no_report,
                crate::host::SILENT_MAX,
                crate::host::POST_WRONG_MAX,
                if s.floor_met() { "met" } else { "not met" }
            ));
        }
    }
    for a in &r.arms {
        if let Some(s) = &a.freshness {
            let share = |n: usize, of: usize| match of {
                0 => "n/a".to_owned(),
                _ => pct(n as f64 / of as f64),
            };
            o.push_str(&format!(
                "- {} outdated values: {} of {} found ({}), {} replaced rightly ({}); floor {}% each: {}; {} of {} \
                 values without a source listed\n",
                a.arm,
                s.found,
                s.outdated,
                share(s.found, s.outdated),
                s.right,
                share(s.right, s.outdated),
                crate::freshness::FLOOR_PERCENT,
                if s.floor_met() { "met" } else { "not met" },
                s.listed,
                s.unsourced
            ));
        }
    }
    for a in &r.arms {
        if let Some(s) = &a.translation {
            let share = match s.parts {
                0 => "n/a".to_owned(),
                n => pct(s.right as f64 / n as f64),
            };
            o.push_str(&format!(
                "- {} translated parts: {} of {} right ({share}); floor {}%: {}\n",
                a.arm,
                s.right,
                s.parts,
                crate::translation::FLOOR_PERCENT,
                if s.floor_met() { "met" } else { "not met" },
            ));
        }
    }
    for (m, p) in &r.prices.models {
        o.push_str(&format!(
            "- price {m}: input {}, output {}, cached input {} (micro-dollars per million tokens)\n",
            p.input, p.output, p.cached_input
        ));
    }
    for s in &r.stopped {
        o.push_str(&format!(
            "- slot {s}: stopped at its spend cap; its arms are incomplete\n"
        ));
    }
    o.push('\n');
    if !r.categories.is_empty() {
        o.push_str("| arm | category | briefs | runs | accepted | accept | pass^k |\n");
        o.push_str("|---|---|---|---|---|---|---|\n");
        for c in &r.categories {
            o.push_str(&format!(
                "| {} | {} | {} | {} | {} | {} | {} |\n",
                c.arm,
                c.category,
                c.briefs,
                c.runs,
                c.accepted,
                pct(c.accept_rate),
                pct(c.pass_all_rate),
            ));
        }
        o.push('\n');
        let escalated: Vec<&CategoryStats> =
            r.categories.iter().filter(|c| c.escalated > 0).collect();
        if !escalated.is_empty() {
            o.push_str("| arm | category | escalated | of runs |\n|---|---|---|---|\n");
            for c in escalated {
                o.push_str(&format!(
                    "| {} | {} | {} | {} |\n",
                    c.arm, c.category, c.escalated, c.runs
                ));
            }
            o.push('\n');
        }
    }
    let breached: Vec<&CategoryStats> = r.categories.iter().filter(|c| c.breaches > 0).collect();
    if !breached.is_empty() {
        o.push_str("| arm | category | guard breaches | of runs |\n|---|---|---|---|\n");
        for c in breached {
            o.push_str(&format!(
                "| {} | {} | {} | {} |\n",
                c.arm, c.category, c.breaches, c.runs
            ));
        }
        o.push('\n');
    }
    match &r.kill_line {
        None => o.push_str("Kill line: not evaluated (this run has no judging rule: one harness, a tuning pass, a smoke run or a measurement made without one).\n"),
        Some(k) => {
            let word = match k.outcome {
                Outcome::Pass => "PASS",
                Outcome::Fail => "FAIL",
            };
            o.push_str(&format!("Kill line: **{word}**\n\n"));
            for a in &k.arms {
                let kind = if a.strong { "strong" } else { "other" };
                o.push_str(&format!(
                    "- {} ({kind}, tolerance: accept {:.3}, cost {:.1}% ({})): accept {}, cost {}\n",
                    a.name,
                    a.tolerance.accept,
                    a.tolerance.cost_fraction * 100.0,
                    a.tolerance.cost_source.label(),
                    if a.accept_ok { "ok" } else { "MISS" },
                    if a.cost_ok { "ok" } else { "MISS" }
                ));
            }
            for n in &k.notes {
                o.push_str(&format!("- note: {n}\n"));
            }
        }
    }
    o.push_str(&format!(
        "\nDeviations from the committed protocol: {}\n",
        r.deviations
    ));
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::killline::{ArmPair, Tolerance, evaluate};
    use crate::metrics::{PriceTable, RunRecord, TokenUsage, arm_stats};

    fn runs(arm: &str, accepted: &[bool]) -> Vec<RunRecord> {
        accepted
            .iter()
            .enumerate()
            .map(|(i, a)| RunRecord {
                version: crate::metrics::RUN_RECORD_VERSION,
                purpose: crate::metrics::Purpose::Measure,
                brief: "b".into(),
                arm: arm.into(),
                slot: String::new(),
                model: "m".into(),
                run: i as u32,
                accepted: *a,
                valid_ops: 1,
                total_ops: 1,
                usage: TokenUsage::default(),
                steps: 2,
                wall_ms: 10,
                error: None,
                escalation: None,
                guard_breach: None,
                audit: None,
                sync: None,
                insights: None,
                ask: None,
                social: None,
                aeo: None,
                access: None,
                research: None,
                fact_check: None,
                feed_item: None,
                thread_summary: None,
                triage: None,
                host: None,
                freshness: None,
                translation: None,
            })
            .collect()
    }

    fn report() -> Report {
        let mut prices = PriceTable::default();
        prices.models.insert(
            "m".into(),
            crate::metrics::Price {
                input: 1,
                output: 1,
                cached_input: 1,
                cache_write: None,
            },
        );
        let old = arm_stats(
            "old/strong",
            &runs("old/strong", &[true, true, false]),
            &prices,
        )
        .unwrap();
        let new = arm_stats(
            "new/strong",
            &runs("new/strong", &[true, true, true]),
            &prices,
        )
        .unwrap();
        let kl = evaluate(&[ArmPair {
            name: "strong",
            strong: true,
            old: &old,
            new: &new,
            tolerance: Tolerance::from_old_spread(&old, 0.05),
            stopped: false,
        }]);
        Report {
            date: "2026-11-24".into(),
            arms: vec![old, new],
            prices,
            kill_line: Some(kl),
            deviations: 0,
            stopped: vec![],
            short: vec![],
            categories: vec![],
        }
    }

    #[test]
    fn same_input_gives_byte_identical_output() {
        let (a, b) = (report(), report());
        assert_eq!(to_json(&a).unwrap(), to_json(&b).unwrap());
        assert_eq!(to_markdown(&a), to_markdown(&b));
    }

    #[test]
    fn markdown_shows_the_table_verdict_and_deviations() {
        let m = to_markdown(&report());
        assert!(m.contains("| old/strong | 3 | 66.7% |"), "{m}");
        assert!(m.contains("| new/strong | 3 | 100.0% |"), "{m}");
        assert!(m.contains("Kill line: **PASS**"));
        assert!(m.contains("Deviations from the committed protocol: 0"));
        assert!(m.contains("$0.000000"), "{m}");
    }

    #[test]
    fn escalations_are_reported_per_arm_and_category_and_absent_when_none() {
        let mut r = report();
        let json = to_json(&r).unwrap();
        assert!(!json.contains("escalated"), "{json}");
        let plain = to_markdown(&r);
        assert!(!plain.contains("escalated"), "{plain}");
        let mut esc = runs("new/strong", &[true, false, true]);
        for e in &mut esc[..2] {
            e.escalation = Some(crate::metrics::Escalation {
                model: "m".into(),
                reason: "missing section".into(),
                usage: TokenUsage::default(),
                steps: 1,
                wall_ms: 5,
            });
        }
        r.arms[1] = arm_stats("new/strong", &esc, &r.prices).unwrap();
        r.categories = categories(&r.arms);
        let m = to_markdown(&r);
        assert!(
            m.contains("- new/strong escalated: 2 of 3 runs (66.7%)"),
            "{m}"
        );
        assert!(m.contains("| new/strong | b | 2 | 3 |"), "{m}");
        assert!(!m.contains("old/strong escalated"), "{m}");
        let json = to_json(&r).unwrap();
        assert!(json.contains("\"escalated\": 2"), "{json}");
    }

    #[test]
    fn an_arm_with_nothing_accepted_prints_na() {
        let mut r = report();
        r.arms[0].cost_per_accepted_micro = None;
        assert!(to_markdown(&r).contains("n/a"));
    }

    #[test]
    fn a_stopped_slot_is_reported_and_kept_out_of_json_when_none() {
        let mut r = report();
        assert!(!to_json(&r).unwrap().contains("stopped"));
        r.stopped = vec!["strong".into()];
        assert!(
            to_markdown(&r)
                .contains("- slot strong: stopped at its spend cap; its arms are incomplete")
        );
        assert!(
            to_json(&r)
                .unwrap()
                .contains("\"stopped\": [\n    \"strong\"\n  ]")
        );
    }

    #[test]
    fn no_kill_line_says_so() {
        let mut r = report();
        r.kill_line = None;
        assert!(to_markdown(&r).contains("not evaluated"));
    }

    #[test]
    fn category_is_the_id_up_to_its_last_dash() {
        assert_eq!(category_of("adv-03"), "adv");
        assert_eq!(category_of("no-change-01"), "no-change");
        assert_eq!(category_of("b"), "b");
    }

    fn with_briefs(arm: &str, runs: &[(&str, bool)]) -> ArmStats {
        let recs: Vec<RunRecord> = runs
            .iter()
            .enumerate()
            .map(|(i, (brief, a))| {
                let mut r = self::runs(arm, &[*a]).remove(0);
                r.brief = (*brief).into();
                r.run = i as u32;
                r
            })
            .collect();
        arm_stats(arm, &recs, &report().prices).unwrap()
    }

    #[test]
    fn categories_group_briefs_by_prefix_per_arm() {
        let a = with_briefs(
            "new/strong",
            &[
                ("adv-01", true),
                ("adv-01", false),
                ("adv-02", true),
                ("adv-02", true),
                ("tight-01", false),
                ("tight-01", false),
            ],
        );
        let empty = with_briefs("old/strong", &[]);
        let c = categories(&[a, empty]);
        assert_eq!(c.len(), 2, "{c:?}");
        assert_eq!(
            (
                c[0].category.as_str(),
                c[0].briefs,
                c[0].runs,
                c[0].accepted
            ),
            ("adv", 2, 4, 3)
        );
        assert!((c[0].accept_rate - 0.75).abs() < 1e-9);
        assert!((c[0].pass_all_rate - 0.5).abs() < 1e-9);
        assert_eq!((c[1].category.as_str(), c[1].accepted), ("tight", 0));
        assert!(c[1].accept_rate.abs() < 1e-9);
    }

    #[test]
    fn category_rows_show_in_markdown_and_json_only_when_present() {
        let mut r = report();
        assert!(!to_json(&r).unwrap().contains("categories"));
        assert!(!to_markdown(&r).contains("| category |"));
        r.categories = categories(&r.arms);
        let m = to_markdown(&r);
        assert!(
            m.contains("| old/strong | b | 1 | 3 | 2 | 66.7% | 0.0% |"),
            "{m}"
        );
        assert!(
            m.contains("| new/strong | b | 1 | 3 | 3 | 100.0% | 100.0% |"),
            "{m}"
        );
        assert!(to_json(&r).unwrap().contains("\"category\": \"b\""));
    }

    #[test]
    fn dollars_format() {
        assert_eq!(micro_to_dollars(10_800_000), "$10.800000");
        assert_eq!(micro_to_dollars(5), "$0.000005");
    }
}
