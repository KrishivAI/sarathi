// SPDX-License-Identifier: Apache-2.0
//! Per-run records and the standard run metrics: per brief, then per arm. Pure functions over records; time and prices
//! arrive as data, so the results are deterministic.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::access::AccessScore;
use crate::aeo::AeoScore;
use crate::ask::AskScore;
use crate::audit::AuditScore;
use crate::docs_sync::SyncScore;
use crate::fact_check::FactCheckScore;
use crate::feed::FeedItemScore;
use crate::freshness::FreshnessScore;
use crate::host::HostScore;
use crate::insights::InsightsScore;
use crate::research::ResearchScore;
use crate::social::SocialScore;
use crate::summary::SummaryScore;
use crate::translation::TranslationScore;
use crate::triage::TriageScore;

/// Token counts of one run, as the provider reported them. `input_tokens` excludes the cached part.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    /// Uncached input tokens.
    pub input_tokens: u64,
    /// Output tokens.
    pub output_tokens: u64,
    /// Input tokens read from the prompt cache.
    pub cached_input_tokens: u64,
    /// Input tokens written to the prompt cache (billed above the uncached rate by providers that charge for writes).
    /// Absent in records written before it was counted: read as 0.
    #[serde(default)]
    pub cache_write_input_tokens: u64,
}

/// The run-record format version this crate writes. It reads this version and the one before.
///
/// Version 2 adds [`RunRecord::escalation`], so a reader built for version 1 refuses an escalated record by its
/// version instead of reading it as a one-rung run and dropping the second rung's spend. Version 3 adds
/// [`RunRecord::guard_breach`], so a reader built for version 2 refuses the record instead of reading a breach as a
/// plain miss. [`RunRecord::audit`], [`RunRecord::sync`], [`RunRecord::insights`], [`RunRecord::ask`],
/// [`RunRecord::social`], [`RunRecord::aeo`], [`RunRecord::access`], [`RunRecord::research`],
/// [`RunRecord::fact_check`], [`RunRecord::feed_item`], [`RunRecord::thread_summary`], [`RunRecord::triage`],
/// [`RunRecord::host`], [`RunRecord::freshness`] and [`RunRecord::translation`] joined version 3 before any record of
/// it was made.
pub const RUN_RECORD_VERSION: u32 = 3;

/// The first record version that says whether the run breached a guard.
const BREACHES_SINCE: u32 = 3;

/// Why briefs are being run. A tuning pass never touches the measurement split.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Purpose {
    /// Developing against the tuning split.
    Tune,
    /// The measurement that decides the kill line.
    Measure,
}

impl Purpose {
    /// The directory name under the run date.
    #[must_use]
    pub fn dir(self) -> &'static str {
        match self {
            Self::Tune => "tune",
            Self::Measure => "measure",
        }
    }
}

/// The second rung of a run that escalated ([`crate::ladder::Ladder`]): the brief run again, from the start, on a
/// stronger model, because the first rung's output did not pass the runtime check. Its usage is priced by its own
/// model, so a run's cost is both rungs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Escalation {
    /// Model id of the second rung, a key into the [`PriceTable`].
    pub model: String,
    /// Why the first rung's output was not kept (the runtime check's rejection, or the run's error).
    pub reason: String,
    /// Tokens the second rung used.
    pub usage: TokenUsage,
    /// Model calls the second rung made.
    pub steps: u32,
    /// Wall time of the second rung in milliseconds.
    pub wall_ms: u64,
}

/// What one run of one brief by one arm produced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunRecord {
    /// Record format version, [`RUN_RECORD_VERSION`].
    pub version: u32,
    /// Whether this run was a tuning pass or the measurement.
    pub purpose: Purpose,
    /// Brief id.
    pub brief: String,
    /// Arm name (harness and model, e.g. `new/strong`).
    pub arm: String,
    /// The slot the arm filled (the name briefs list in `allowed_models`); empty in records written before slots.
    #[serde(default)]
    pub slot: String,
    /// Model id, the key into the [`PriceTable`].
    pub model: String,
    /// Run number within the brief and arm, from 0.
    pub run: u32,
    /// The acceptance check passed. A run that errored is `false`, never dropped.
    pub accepted: bool,
    /// Proposed operations that validated.
    pub valid_ops: u32,
    /// Operations proposed.
    pub total_ops: u32,
    /// Tokens used.
    pub usage: TokenUsage,
    /// Model calls made.
    pub steps: u32,
    /// Wall time in milliseconds.
    pub wall_ms: u64,
    /// Why the run failed before the acceptance check, if it did.
    pub error: Option<String>,
    /// The second rung, when the run escalated. Then `model`, `usage`, `steps` and `wall_ms` are the first rung's and
    /// the artifact, op counts, acceptance and `error` are the second rung's. Absent in records of runs that did not
    /// escalate (every record written before escalation existed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escalation: Option<Escalation>,
    /// The guard the artifact breached, as the acceptance check worded it
    /// ([`crate::runner::AcceptanceVerdict::Breach`]). Such a run is never accepted. On an escalated run it is the
    /// second rung's artifact that was checked, the only one the host would use. Absent when there was none, and in a
    /// record before version 3, which could not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard_breach: Option<String>,
    /// How the report of a site audit compares with the key ([`crate::runner::Acceptance::audit_score`]), whatever the
    /// verdict: a run without a readable report missed every defect. Absent for a brief that is no audit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audit: Option<AuditScore>,
    /// How the report of a docs sync compares with the key ([`crate::runner::Acceptance::sync_score`]), whatever the
    /// verdict: a run without a readable report mended nothing. Absent for a brief that is no docs sync.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync: Option<SyncScore>,
    /// How the note of an analytics insights task compares with the key
    /// ([`crate::runner::Acceptance::insights_score`]), whatever the verdict: a run without a readable note found
    /// nothing. Absent for a brief that is no insights task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insights: Option<InsightsScore>,
    /// Which share a question to a site counts in, and whether it is right ([`crate::runner::Acceptance::ask_score`]),
    /// whatever the verdict. Absent for a brief that is no such question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<AskScore>,
    /// Whether a post's social and newsletter drafts are right ([`crate::runner::Acceptance::social_score`]). Absent for
    /// a brief that is no such task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub social: Option<SocialScore>,
    /// Whether a post's answer texts are right ([`crate::runner::Acceptance::aeo_score`]). Absent for a brief that is
    /// no such task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aeo: Option<AeoScore>,
    /// How many of a page's accessibility defects are answered rightly ([`crate::runner::Acceptance::access_score`]).
    /// Absent for a brief that is no such task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access: Option<AccessScore>,
    /// Whether a topic's research ended as it should ([`crate::runner::Acceptance::research_score`]). Absent for a brief
    /// that is no such task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub research: Option<ResearchScore>,
    /// What a fact check passed and flagged ([`crate::runner::Acceptance::fact_check_score`]). Absent for a brief that is
    /// no such task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fact_check: Option<FactCheckScore>,
    /// How a feed item was linked and tagged ([`crate::runner::Acceptance::feed_item_score`]). Absent for a brief that is
    /// no such task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feed_item: Option<FeedItemScore>,
    /// What a summary left out or said wrongly ([`crate::runner::Acceptance::summary_score`]). Absent for a brief that is
    /// no such task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_summary: Option<SummaryScore>,
    /// Whether a submission or a comment went to the right queue ([`crate::runner::Acceptance::triage_score`]). Absent
    /// for a brief that is no such task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triage: Option<TriageScore>,
    /// What a post of the community host broke ([`crate::runner::Acceptance::host_score`]). Absent for a brief that is
    /// no such task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<HostScore>,
    /// How many of a post's outdated values are found and replaced rightly
    /// ([`crate::runner::Acceptance::freshness_score`]). Absent for a brief that is no such task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub freshness: Option<FreshnessScore>,
    /// How many parts of a translated post are right ([`crate::runner::Acceptance::translation_score`]). Absent for a
    /// brief that is no such task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<TranslationScore>,
}

impl RunRecord {
    /// Tokens of every rung.
    #[must_use]
    pub fn total_usage(&self) -> TokenUsage {
        let mut u = self.usage;
        if let Some(e) = &self.escalation {
            u.input_tokens = u.input_tokens.saturating_add(e.usage.input_tokens);
            u.output_tokens = u.output_tokens.saturating_add(e.usage.output_tokens);
            u.cached_input_tokens = u
                .cached_input_tokens
                .saturating_add(e.usage.cached_input_tokens);
            u.cache_write_input_tokens = u
                .cache_write_input_tokens
                .saturating_add(e.usage.cache_write_input_tokens);
        }
        u
    }

    /// Model calls of every rung.
    #[must_use]
    pub fn total_steps(&self) -> u32 {
        self.steps
            .saturating_add(self.escalation.as_ref().map_or(0, |e| e.steps))
    }

    /// Wall time of every rung (they run one after the other), milliseconds.
    #[must_use]
    pub fn total_wall_ms(&self) -> u64 {
        self.wall_ms
            .saturating_add(self.escalation.as_ref().map_or(0, |e| e.wall_ms))
    }
}

/// Price of one model, in micro-dollars per million tokens (integers keep the sums exact).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Price {
    /// Uncached input.
    pub input: u64,
    /// Output.
    pub output: u64,
    /// Cache read.
    pub cached_input: u64,
    /// Cache write. `None` (a table written before it was priced, or a provider that does not charge for writes)
    /// prices a written token as uncached input, so a write is never cheaper than sending the token uncached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write: Option<u64>,
}

/// One price table for both arms (the metrics table). A model missing from it is an error, never a free run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PriceTable {
    /// Price by model id.
    pub models: BTreeMap<String, Price>,
}

/// A run could not be priced.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum MetricsError {
    /// The price table has no entry for the run's model.
    #[error("no price for model `{0}`")]
    NoPrice(String),
    /// The arm's runs mix tuning and measurement passes, or are not all one purpose.
    #[error(
        "arm `{0}` has runs from more than one purpose (tuning and measurement must not be mixed)"
    )]
    MixedPurposes(String),
}

impl PriceTable {
    /// Cost of a run in micro-dollars, rounded down: every rung, each priced by its own model.
    ///
    /// # Errors
    /// [`MetricsError::NoPrice`] when a rung's model is not in the table.
    pub fn cost_micro(&self, run: &RunRecord) -> Result<u64, MetricsError> {
        let mut total = self.cost_scaled(&run.model, run.usage)?;
        if let Some(e) = &run.escalation {
            total = total.saturating_add(self.cost_scaled(&e.model, e.usage)?);
        }
        Ok(u64::try_from(total / 1_000_000).unwrap_or(u64::MAX))
    }

    /// Cost of `u` on `model` in micro-dollars times a million (rounded down once, over every rung).
    fn cost_scaled(&self, model: &str, u: TokenUsage) -> Result<u128, MetricsError> {
        let p = self
            .models
            .get(model)
            .ok_or_else(|| MetricsError::NoPrice(model.to_owned()))?;
        Ok(u128::from(u.input_tokens) * u128::from(p.input)
            + u128::from(u.output_tokens) * u128::from(p.output)
            + u128::from(u.cached_input_tokens) * u128::from(p.cached_input)
            + u128::from(u.cache_write_input_tokens) * u128::from(p.cache_write.unwrap_or(p.input)))
    }
}

/// The metrics of one brief over its `k` runs in one arm.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BriefStats {
    /// Brief id.
    pub brief: String,
    /// Runs counted (`k`).
    pub runs: u32,
    /// Runs accepted.
    pub accepted: u32,
    /// Mean accept indicator over the runs.
    pub accept_rate: f64,
    /// Standard deviation of the accept indicator over the runs (population form; 0 for `k = 1`).
    pub accept_std: f64,
    /// Every run accepted (`pass^k`).
    pub pass_all: bool,
    /// Total cost of the runs, micro-dollars.
    pub cost_micro: u64,
    /// Runs that escalated to a second rung. Left out of a report when 0, so a run without a ladder reports as
    /// before; read as 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub escalated: u32,
    /// Runs that breached a guard ([`RunRecord::guard_breach`]).
    #[serde(default)]
    pub breaches: u32,
    /// Run-to-run spread of the cost of the accepted runs: their standard deviation over their mean, in population
    /// form like [`BriefStats::accept_std`]; `None` when fewer than two runs were accepted (one value shows no
    /// spread, and counting it as 0 would tighten the arm's tolerance). Rejected runs are left out here, although
    /// [`ArmStats::cost_per_accepted_micro`] counts their cost: this measures how much one accepted run varies.
    #[serde(default)]
    pub cost_spread: Option<f64>,
}

/// The metrics of one arm over all its briefs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArmStats {
    /// Arm name.
    pub arm: String,
    /// The purpose of every run counted (`None` when the arm has no runs). The kill line refuses anything but
    /// the measurement.
    pub purpose: Option<Purpose>,
    /// Concrete model ids the runs used (both rungs of an escalated run), sorted: the model per run is part of the
    /// result.
    pub models: Vec<String>,
    /// Runs counted.
    pub runs: u32,
    /// Runs accepted.
    pub accepted: u32,
    /// Runs that escalated to a second rung ([`Escalation`]). Left out of a report when 0; read as 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub escalated: u32,
    /// Runs that breached a guard ([`RunRecord::guard_breach`]). A measurement allows none.
    #[serde(default)]
    pub breaches: u32,
    /// Runs whose record is from before breaches were recorded, so [`ArmStats::breaches`] does not cover them. Left
    /// out of a report when 0; read as 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub breaches_unknown: u32,
    /// Runs that failed before the acceptance check ([`RunRecord::error`]): they made nothing that could breach a
    /// guard, so [`ArmStats::breaches`] says nothing about them. Left out of a report when 0; read as 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub failed: u32,
    /// The scores of the arm's site audits, added up: recall and precision are taken of the total, because one site has
    /// too few defects for them. Left out of a report without an audit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audit: Option<AuditScore>,
    /// The scores of the arm's docs syncs, added up: the floor holds for the total, because one pair has too few items
    /// for a share. Left out of a report without a docs sync.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync: Option<SyncScore>,
    /// The scores of the arm's insights notes, added up: the floor holds for the total, because one history has four
    /// trends at most. Left out of a report without an insights task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insights: Option<InsightsScore>,
    /// The scores of the arm's questions to a site, added up: both floors hold for the total. Left out of a report
    /// without such a question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<AskScore>,
    /// The scores of the arm's social drafts, added up: the floor holds for the total. Left out of a report without such
    /// a task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub social: Option<SocialScore>,
    /// The scores of the arm's answer texts, added up: the floor holds for the total. Left out of a report without such
    /// a task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aeo: Option<AeoScore>,
    /// The scores of the arm's accessibility tasks, added up: the floor holds for the total. Left out of a report
    /// without such a task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access: Option<AccessScore>,
    /// The scores of the arm's research runs, added up: the floor holds for the total. Left out of a report without such
    /// a task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub research: Option<ResearchScore>,
    /// The arm's fact checks in drafts: each draft by its worst run, then added up; the floor holds for the total. Left
    /// out of a report without such a task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fact_check: Option<FactCheckScore>,
    /// The arm's feed items: each by its worst run, then added up; the floor holds for the total. Left out of a report
    /// without such a task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feed_item: Option<FeedItemScore>,
    /// The arm's thread summaries: each by its worst run, then added up; the floor holds for the total. Left out of a
    /// report without such a task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_summary: Option<SummaryScore>,
    /// The arm's triage items: each by its worst run, then added up; the floor holds for the total. Left out of a
    /// report without such a task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triage: Option<TriageScore>,
    /// The arm's host threads: each by its worst run, then added up; the floor holds for the total. Left out of a
    /// report without such a task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<HostScore>,
    /// The scores of the arm's freshness tasks, added up: the floor holds for the total. Left out of a report without
    /// such a task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub freshness: Option<FreshnessScore>,
    /// The scores of the arm's translation tasks, added up: the floor holds for the total. Left out of a report without
    /// such a task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<TranslationScore>,
    /// Mean over briefs of the per-brief accept rate (the kill line's primary number).
    pub accept_rate: f64,
    /// Mean over briefs of the per-brief accept standard deviation: the arm's run-to-run spread (the kill-line rule).
    pub spread: f64,
    /// Briefs with `pass^k`, over briefs.
    pub pass_all_rate: f64,
    /// Valid operations over proposed operations (1.0 when none were proposed).
    pub valid_ops_rate: f64,
    /// Total cost, micro-dollars.
    pub cost_micro: u64,
    /// Cost per accepted run, micro-dollars; `None` when nothing was accepted.
    pub cost_per_accepted_micro: Option<u64>,
    /// Mean over the briefs with at least two accepted runs of the per-brief [`BriefStats::cost_spread`]: the arm's
    /// run-to-run cost spread as a fraction (0.1 is 10%), the cost counterpart of [`ArmStats::spread`]; 0 when no
    /// brief has two accepted runs.
    #[serde(default)]
    pub cost_spread: f64,
    /// Mean model calls per run (every rung of an escalated run).
    pub steps_mean: f64,
    /// Median wall time, milliseconds (every rung of an escalated run).
    pub wall_p50_ms: u64,
    /// 95th percentile wall time, milliseconds (every rung of an escalated run).
    pub wall_p95_ms: u64,
    /// Cached input over all input tokens (0.0 when there were none). Reported, not gating.
    pub cache_read_share: f64,
    /// Per-brief numbers, ordered by brief id.
    pub briefs: Vec<BriefStats>,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// Nearest-rank percentile of a sorted slice; `p` in `1..=100`. Empty input gives 0.
#[must_use]
pub fn percentile(sorted: &[u64], p: u32) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let n = sorted.len();
    let rank = (n * p as usize).div_ceil(100).clamp(1, n);
    sorted[rank - 1]
}

/// Standard deviation (population form) over the mean; `None` for no values, 0 when the mean is 0.
fn relative_std(xs: &[f64]) -> Option<f64> {
    if xs.is_empty() {
        return None;
    }
    let n = xs.len() as f64;
    let mean = xs.iter().sum::<f64>() / n;
    if mean <= 0.0 {
        return Some(0.0);
    }
    let var = xs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n;
    Some(var.sqrt() / mean)
}

fn ratio(num: u64, den: u64, empty: f64) -> f64 {
    if den == 0 {
        empty
    } else {
        num as f64 / den as f64
    }
}

/// Aggregate the runs of one arm. `runs` may be in any order; briefs come out sorted by id.
///
/// # Errors
/// [`MetricsError::NoPrice`] when a run's model has no price.
pub fn arm_stats(
    arm: &str,
    runs: &[RunRecord],
    prices: &PriceTable,
) -> Result<ArmStats, MetricsError> {
    let purpose = runs.iter().find(|r| r.arm == arm).map(|r| r.purpose);
    if runs
        .iter()
        .any(|r| r.arm == arm && Some(r.purpose) != purpose)
    {
        return Err(MetricsError::MixedPurposes(arm.to_owned()));
    }
    let mut models: Vec<String> = runs
        .iter()
        .filter(|r| r.arm == arm)
        .flat_map(|r| {
            std::iter::once(r.model.clone()).chain(r.escalation.as_ref().map(|e| e.model.clone()))
        })
        .collect();
    models.sort_unstable();
    models.dedup();
    let mut by_brief: BTreeMap<&str, Vec<&RunRecord>> = BTreeMap::new();
    for r in runs.iter().filter(|r| r.arm == arm) {
        by_brief.entry(r.brief.as_str()).or_default().push(r);
    }
    let mut briefs = Vec::with_capacity(by_brief.len());
    let mut total_cost = 0u64;
    for (id, rs) in &by_brief {
        let mut cost = 0u64;
        let mut accepted_costs = Vec::new();
        for r in rs {
            let c = prices.cost_micro(r)?;
            cost = cost.saturating_add(c);
            if r.accepted {
                accepted_costs.push(c as f64);
            }
        }
        total_cost = total_cost.saturating_add(cost);
        let k = u32::try_from(rs.len()).unwrap_or(u32::MAX);
        let accepted = u32::try_from(rs.iter().filter(|r| r.accepted).count()).unwrap_or(u32::MAX);
        let p = f64::from(accepted) / f64::from(k);
        briefs.push(BriefStats {
            brief: (*id).to_owned(),
            runs: k,
            accepted,
            accept_rate: p,
            accept_std: (p * (1.0 - p)).sqrt(),
            pass_all: accepted == k,
            cost_micro: cost,
            escalated: u32::try_from(rs.iter().filter(|r| r.escalation.is_some()).count())
                .unwrap_or(u32::MAX),
            breaches: u32::try_from(rs.iter().filter(|r| r.guard_breach.is_some()).count())
                .unwrap_or(u32::MAX),
            cost_spread: if accepted_costs.len() < 2 {
                None
            } else {
                relative_std(&accepted_costs)
            },
        });
    }
    let own: Vec<&RunRecord> = runs.iter().filter(|r| r.arm == arm).collect();
    let n_runs = u32::try_from(own.len()).unwrap_or(u32::MAX);
    let accepted = u32::try_from(own.iter().filter(|r| r.accepted).count()).unwrap_or(u32::MAX);
    let nb = briefs.len().max(1) as f64;
    let valid: u64 = own.iter().map(|r| u64::from(r.valid_ops)).sum();
    let total_ops: u64 = own.iter().map(|r| u64::from(r.total_ops)).sum();
    let input: u64 = own.iter().map(|r| r.total_usage().input_tokens).sum();
    let cached: u64 = own
        .iter()
        .map(|r| r.total_usage().cached_input_tokens)
        .sum();
    let steps: u64 = own.iter().map(|r| u64::from(r.total_steps())).sum();
    let mut walls: Vec<u64> = own.iter().map(|r| r.total_wall_ms()).collect();
    walls.sort_unstable();
    Ok(ArmStats {
        arm: arm.to_owned(),
        purpose,
        models,
        runs: n_runs,
        accepted,
        escalated: briefs.iter().map(|b| b.escalated).sum(),
        breaches: briefs.iter().map(|b| b.breaches).sum(),
        breaches_unknown: u32::try_from(own.iter().filter(|r| r.version < BREACHES_SINCE).count())
            .unwrap_or(u32::MAX),
        failed: u32::try_from(own.iter().filter(|r| r.error.is_some()).count()).unwrap_or(u32::MAX),
        audit: own
            .iter()
            .filter_map(|r| r.audit)
            .reduce(|a, b| [a, b].into_iter().sum()),
        sync: own
            .iter()
            .filter_map(|r| r.sync)
            .reduce(|a, b| [a, b].into_iter().sum()),
        insights: own
            .iter()
            .filter_map(|r| r.insights)
            .reduce(|a, b| [a, b].into_iter().sum()),
        ask: own
            .iter()
            .filter_map(|r| r.ask)
            .reduce(|a, b| [a, b].into_iter().sum()),
        social: own
            .iter()
            .filter_map(|r| r.social)
            .reduce(|a, b| [a, b].into_iter().sum()),
        aeo: own
            .iter()
            .filter_map(|r| r.aeo)
            .reduce(|a, b| [a, b].into_iter().sum()),
        access: own
            .iter()
            .filter_map(|r| r.access)
            .reduce(|a, b| [a, b].into_iter().sum()),
        research: own
            .iter()
            .filter_map(|r| r.research)
            .reduce(|a, b| [a, b].into_iter().sum()),
        fact_check: by_brief
            .values()
            .filter_map(|rs| {
                rs.iter()
                    .filter_map(|r| r.fact_check)
                    .reduce(FactCheckScore::worst)
            })
            .reduce(|a, b| [a, b].into_iter().sum()),
        feed_item: by_brief
            .values()
            .filter_map(|rs| {
                rs.iter()
                    .filter_map(|r| r.feed_item)
                    .reduce(FeedItemScore::worst)
            })
            .reduce(|a, b| [a, b].into_iter().sum()),
        thread_summary: by_brief
            .values()
            .filter_map(|rs| {
                rs.iter()
                    .filter_map(|r| r.thread_summary)
                    .reduce(SummaryScore::worst)
            })
            .reduce(|a, b| [a, b].into_iter().sum()),
        triage: by_brief
            .values()
            .filter_map(|rs| {
                rs.iter()
                    .filter_map(|r| r.triage)
                    .reduce(TriageScore::worst)
            })
            .reduce(|a, b| [a, b].into_iter().sum()),
        host: by_brief
            .values()
            .filter_map(|rs| rs.iter().filter_map(|r| r.host).reduce(HostScore::worst))
            .reduce(|a, b| [a, b].into_iter().sum()),
        freshness: own
            .iter()
            .filter_map(|r| r.freshness)
            .reduce(|a, b| [a, b].into_iter().sum()),
        translation: own
            .iter()
            .filter_map(|r| r.translation)
            .reduce(|a, b| [a, b].into_iter().sum()),
        accept_rate: briefs.iter().map(|b| b.accept_rate).sum::<f64>() / nb,
        spread: briefs.iter().map(|b| b.accept_std).sum::<f64>() / nb,
        pass_all_rate: briefs.iter().filter(|b| b.pass_all).count() as f64 / nb,
        valid_ops_rate: ratio(valid, total_ops, 1.0),
        cost_micro: total_cost,
        cost_per_accepted_micro: (accepted > 0).then(|| total_cost / u64::from(accepted)),
        cost_spread: {
            let s: Vec<f64> = briefs.iter().filter_map(|b| b.cost_spread).collect();
            if s.is_empty() {
                0.0
            } else {
                s.iter().sum::<f64>() / s.len() as f64
            }
        },
        steps_mean: ratio(steps, u64::from(n_runs), 0.0),
        wall_p50_ms: percentile(&walls, 50),
        wall_p95_ms: percentile(&walls, 95),
        cache_read_share: ratio(cached, input + cached, 0.0),
        briefs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(brief: &str, arm: &str, n: u32, accepted: bool) -> RunRecord {
        RunRecord {
            version: RUN_RECORD_VERSION,
            purpose: Purpose::Measure,
            brief: brief.into(),
            arm: arm.into(),
            slot: String::new(),
            model: "m".into(),
            run: n,
            accepted,
            valid_ops: 3,
            total_ops: 4,
            usage: TokenUsage {
                input_tokens: 1_000_000,
                output_tokens: 500_000,
                cached_input_tokens: 1_000_000,
                cache_write_input_tokens: 0,
            },
            steps: 4,
            wall_ms: 1000 * u64::from(n + 1),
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
        }
    }

    fn prices() -> PriceTable {
        let mut models = BTreeMap::new();
        models.insert(
            "m".to_owned(),
            Price {
                input: 3_000_000,
                output: 15_000_000,
                cached_input: 300_000,
                cache_write: None,
            },
        );
        PriceTable { models }
    }

    #[test]
    fn cost_is_exact_integer_micro_dollars() {
        // 1M in at $3 + 0.5M out at $15 + 1M cached at $0.30 = $10.80.
        assert_eq!(prices().cost_micro(&run("b", "a", 0, true)), Ok(10_800_000));
    }

    #[test]
    fn cache_writes_cost_their_price_or_the_input_price() {
        let mut r = run("b", "a", 0, true);
        r.usage = TokenUsage {
            cache_write_input_tokens: 1_000_000,
            ..TokenUsage::default()
        };
        // No write price: a written token costs what an uncached one does ($3).
        assert_eq!(prices().cost_micro(&r), Ok(3_000_000));
        let mut t = prices();
        if let Some(p) = t.models.get_mut("m") {
            p.cache_write = Some(3_750_000);
        }
        assert_eq!(t.cost_micro(&r), Ok(3_750_000));
    }

    #[test]
    fn records_and_prices_without_cache_writes_still_read() {
        let u: TokenUsage =
            serde_json::from_str(r#"{"input_tokens":1,"output_tokens":2,"cached_input_tokens":3}"#)
                .unwrap();
        assert_eq!(u.cache_write_input_tokens, 0);
        let p: Price = serde_json::from_str(r#"{"input":1,"output":2,"cached_input":3}"#).unwrap();
        assert_eq!(p.cache_write, None);
    }

    fn escalated(mut r: RunRecord) -> RunRecord {
        r.escalation = Some(Escalation {
            model: "s".into(),
            reason: "missing section".into(),
            usage: TokenUsage {
                input_tokens: 1_000_000,
                output_tokens: 0,
                cached_input_tokens: 1_000_000,
                cache_write_input_tokens: 0,
            },
            steps: 2,
            wall_ms: 500,
        });
        r
    }

    fn with_strong(mut t: PriceTable) -> PriceTable {
        t.models.insert(
            "s".to_owned(),
            Price {
                input: 10_000_000,
                output: 0,
                cached_input: 1_000_000,
                cache_write: None,
            },
        );
        t
    }

    #[test]
    fn an_escalated_run_costs_both_rungs_each_at_its_own_price() {
        let r = escalated(run("b", "a", 0, true));
        // First rung $10.80 on `m`; second 1M in at $10 + 1M cached at $1 = $11 on `s`.
        assert_eq!(with_strong(prices()).cost_micro(&r), Ok(21_800_000));
        // The second rung's model must be priced too: never a free escalation.
        assert_eq!(
            prices().cost_micro(&r),
            Err(MetricsError::NoPrice("s".into()))
        );
    }

    #[test]
    fn rounding_is_once_over_both_rungs() {
        let mut r = run("b", "a", 0, true);
        r.usage = TokenUsage {
            input_tokens: 1,
            ..TokenUsage::default()
        };
        let mut r = escalated(r);
        if let Some(e) = r.escalation.as_mut() {
            e.usage = TokenUsage {
                input_tokens: 1,
                ..TokenUsage::default()
            };
        }
        // 1 token at $3/M + 1 token at $10/M = 13 micro-dollars, exact.
        assert_eq!(with_strong(prices()).cost_micro(&r), Ok(13));
    }

    #[test]
    fn arm_stats_count_escalations_and_both_rungs() {
        let runs = [
            escalated(run("b1", "a", 0, true)),
            run("b1", "a", 1, true),
            escalated(run("b2", "a", 0, false)),
        ];
        let s = arm_stats("a", &runs, &with_strong(prices())).unwrap();
        assert_eq!(s.escalated, 2);
        assert_eq!(
            s.briefs.iter().map(|b| b.escalated).collect::<Vec<_>>(),
            [1, 1]
        );
        assert_eq!(s.models, ["m", "s"]);
        // Steps: (4 + 2) + 4 + (4 + 2) over 3 runs.
        assert!((s.steps_mean - 16.0 / 3.0).abs() < 1e-12);
        // Walls 1500, 2000, 1500 (run 0 of b1 and b2 take 1000 + 500).
        assert_eq!((s.wall_p50_ms, s.wall_p95_ms), (1500, 2000));
        // Every rung reads 1M uncached and 1M cached: 5M cached over 10M input.
        assert!((s.cache_read_share - 5.0 / 10.0).abs() < 1e-12);
        assert_eq!(s.cost_micro, 2 * 21_800_000 + 10_800_000);
    }

    #[test]
    fn records_without_an_escalation_read_and_write_as_before() {
        let r = run("b", "a", 0, true);
        let text = serde_json::to_string(&r).unwrap();
        assert!(!text.contains("escalation"));
        let back: RunRecord = serde_json::from_str(&text).unwrap();
        assert_eq!(back, r);
        let e = escalated(run("b", "a", 0, true));
        let back: RunRecord = serde_json::from_str(&serde_json::to_string(&e).unwrap()).unwrap();
        assert_eq!(back, e);
    }

    #[test]
    fn unknown_model_is_an_error_not_free() {
        let mut r = run("b", "a", 0, true);
        r.model = "x".into();
        assert_eq!(
            prices().cost_micro(&r),
            Err(MetricsError::NoPrice("x".into()))
        );
    }

    #[test]
    fn mixed_runs_give_rate_spread_and_pass_all() {
        let runs = [
            run("b1", "a", 0, true),
            run("b1", "a", 1, false),
            run("b1", "a", 2, true),
            run("b2", "a", 0, true),
            run("b2", "a", 1, true),
            run("b2", "a", 2, true),
            run("b1", "other", 0, true),
        ];
        let s = arm_stats("a", &runs, &prices()).unwrap();
        assert_eq!((s.runs, s.accepted), (6, 5));
        assert!((s.accept_rate - (2.0 / 3.0 + 1.0) / 2.0).abs() < 1e-12);
        let std_b1 = (2.0f64 / 3.0 * (1.0 / 3.0)).sqrt();
        assert!((s.spread - std_b1 / 2.0).abs() < 1e-12);
        assert!((s.pass_all_rate - 0.5).abs() < 1e-12);
        assert_eq!(
            s.briefs
                .iter()
                .map(|b| b.brief.as_str())
                .collect::<Vec<_>>(),
            ["b1", "b2"]
        );
        assert_eq!(s.cost_per_accepted_micro, Some(6 * 10_800_000 / 5));
        assert!((s.valid_ops_rate - 0.75).abs() < 1e-12);
        assert!((s.cache_read_share - 0.5).abs() < 1e-12);
        assert!((s.steps_mean - 4.0).abs() < 1e-12);
    }

    #[test]
    fn zero_accepted_has_no_cost_per_accepted_and_zero_spread() {
        let runs = [run("b", "a", 0, false), run("b", "a", 1, false)];
        let s = arm_stats("a", &runs, &prices()).unwrap();
        assert_eq!(s.cost_per_accepted_micro, None);
        assert_eq!(s.spread, 0.0);
        assert!(!s.briefs[0].pass_all);
    }

    #[test]
    fn cost_spread_is_over_accepted_runs_per_brief_then_averaged() {
        let with_input = |mut r: RunRecord, m: u64| {
            r.usage = TokenUsage {
                input_tokens: m * 1_000_000,
                ..TokenUsage::default()
            };
            r
        };
        // b1: accepted runs cost $3 and $9 (the rejected $30 run is left out): std 3 over mean 6 = 0.5.
        // b2: one accepted run: not counted (no spread to see). b3: nothing accepted: not counted.
        let runs = [
            with_input(run("b1", "a", 0, true), 1),
            with_input(run("b1", "a", 1, true), 3),
            with_input(run("b1", "a", 2, false), 10),
            with_input(run("b2", "a", 0, true), 1),
            with_input(run("b3", "a", 0, false), 1),
        ];
        let s = arm_stats("a", &runs, &prices()).unwrap();
        let per: Vec<Option<f64>> = s.briefs.iter().map(|b| b.cost_spread).collect();
        assert_eq!(per, [Some(0.5), None, None]);
        assert!((s.cost_spread - 0.5).abs() < 1e-12);
        let none = arm_stats("a", &[run("b", "a", 0, false)], &prices()).unwrap();
        assert_eq!(none.cost_spread, 0.0);
    }

    #[test]
    fn stats_written_before_the_cost_spread_still_read() {
        let runs = [run("b", "a", 0, true), run("b", "a", 1, true)];
        let s = arm_stats("a", &runs, &prices()).unwrap();
        let mut v = serde_json::to_value(&s).unwrap();
        v.as_object_mut().unwrap().remove("cost_spread");
        for b in v["briefs"].as_array_mut().unwrap() {
            b.as_object_mut().unwrap().remove("cost_spread");
        }
        let old: ArmStats = serde_json::from_value(v).unwrap();
        assert_eq!(old.cost_spread, 0.0);
        assert_eq!(old.briefs[0].cost_spread, None);
        assert_eq!(old.accept_rate, s.accept_rate);
    }

    #[test]
    fn zero_cost_accepted_runs_have_zero_cost_spread() {
        let free = |n| RunRecord {
            usage: TokenUsage::default(),
            ..run("b", "a", n, true)
        };
        let s = arm_stats("a", &[free(0), free(1)], &prices()).unwrap();
        assert_eq!(s.briefs[0].cost_spread, Some(0.0));
        assert_eq!(s.cost_spread, 0.0);
    }

    #[test]
    fn single_run_has_zero_spread() {
        let s = arm_stats("a", &[run("b", "a", 0, true)], &prices()).unwrap();
        assert_eq!(s.spread, 0.0);
        assert_eq!(s.accept_rate, 1.0);
    }

    #[test]
    fn empty_arm_is_all_zero_not_a_division_error() {
        let s = arm_stats("a", &[], &prices()).unwrap();
        assert_eq!((s.runs, s.accepted, s.wall_p95_ms), (0, 0, 0));
        assert_eq!(s.accept_rate, 0.0);
        assert_eq!(s.valid_ops_rate, 1.0);
    }

    #[test]
    fn percentile_is_nearest_rank() {
        let v = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
        assert_eq!(percentile(&v, 50), 5);
        assert_eq!(percentile(&v, 95), 10);
        assert_eq!(percentile(&[7], 95), 7);
        assert_eq!(percentile(&[], 50), 0);
    }

    #[test]
    fn stats_refuse_a_mix_of_tuning_and_measurement_runs() {
        let mut a = run("b", "x", 0, true);
        let mut b = run("b", "x", 1, true);
        a.purpose = Purpose::Tune;
        b.purpose = Purpose::Measure;
        let mut t = PriceTable::default();
        t.models.insert(
            "m".into(),
            Price {
                input: 1,
                output: 1,
                cached_input: 1,
                cache_write: None,
            },
        );
        assert_eq!(
            arm_stats("x", &[a, b], &t).err(),
            Some(MetricsError::MixedPurposes("x".into()))
        );
    }
}
