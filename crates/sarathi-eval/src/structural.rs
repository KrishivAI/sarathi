// SPDX-License-Identifier: Apache-2.0
//! The structural acceptance check ([`Structural`]): the proposal changed something through a valid operation (or, on
//! a brief whose `no_change_ok` is set, issued no operation and said why), the
//! host's validator reports no error on the result, every required section is still there, and every text colour pair
//! has enough contrast. Then the brief's own rules ([`crate::expect::Expect`], brief set version 4) must hold.
//!
//! The check knows nothing about a host's page format. A harness reports those facts as a [`Proposal`] and puts its
//! JSON in [`HarnessOutput::artifact`]; both harnesses of a comparison must fill it with the same host code, so the
//! rule falls on both alike.

use serde::{Deserialize, Serialize};

use crate::brief::Brief;
use crate::runner::{Acceptance, AcceptanceVerdict, HarnessOutput};

/// The [`Proposal`] format version this crate writes (2 added `no_change_reason`, 3 added `tokens`, 4 added
/// `no_change_kind`). It reads this version and every one before.
pub const PROPOSAL_VERSION: u32 = 4;

/// The name a brief's `acceptance` field gives the structural check.
pub const STRUCTURAL: &str = "structural";

/// The WCAG AA contrast ratio for normal-size text.
pub const AA_CONTRAST: f64 = 4.5;

/// What a host says about the result of one run, as the harness's artifact.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    /// Format version, [`PROPOSAL_VERSION`].
    pub proposal: u32,
    /// What the host's validator finds wrong with the final state; empty when it is valid.
    pub errors: Vec<String>,
    /// The sections the result must keep (for a page: those it had before the run).
    pub required_sections: Vec<String>,
    /// The sections the result has.
    pub sections: Vec<String>,
    /// The contrast of each text colour pair of the result.
    pub contrast: Vec<Contrast>,
    /// The run's final answer when it issued no operation and finished (not cut off by a step or budget cap, whose
    /// stock reply is no reason): why it left the site as it is. Version 2; absent when the run changed something, was
    /// cut off, or the host does not report it. A version-1 proposal that carries it is refused as unreadable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_change_reason: Option<String>,
    /// The host's final token set as JSON, which a brief's `token` rules point into. Version 3; absent when the host
    /// does not report it (a `token` rule then fails). A version-2 or older proposal that carries it is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<serde_json::Value>,
    /// What kind of no-change answer `no_change_reason` is, as the run declared it. Version 4; absent when the run
    /// declared none (or changed something). The acceptance check ignores it: the brief says whether no change is
    /// right. A runtime trigger ([`crate::ladder::AlreadyMetCheck`]) may keep an [`NoChangeKind::AlreadyMet`] answer. A
    /// version-3 or older proposal that carries it is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_change_kind: Option<NoChangeKind>,
}

/// The kind of no-change answer a run declares with its reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoChangeKind {
    /// The request is already true of the site; the reason names the evidence.
    AlreadyMet,
    /// The request needs something the run does not have (content, a choice) and asks for it.
    NeedsInput,
    /// The run declines the request (it would break a rule, or it is out of scope).
    Declined,
}

/// The contrast of one text colour on its background.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contrast {
    /// Which pair, for the reason a run was refused (`text on background`).
    pub pair: String,
    /// The WCAG contrast ratio, from 1 to 21.
    pub ratio: f64,
}

impl Proposal {
    /// The artifact text: this proposal as JSON.
    ///
    /// # Errors
    /// Serialisation failure (not expected for these types; a ratio that is not finite is written as `null`, which the
    /// check refuses to read).
    pub fn to_artifact(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }
}

/// Why the structural check refused a run. The first rule broken, in the order of the variants.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Rejection {
    /// The artifact is not a proposal this crate reads.
    #[error("the artifact is not a proposal: {0}")]
    Unreadable(String),
    /// No operation of the run was valid, so nothing was proposed.
    #[error("no valid operation: nothing was proposed")]
    NoValidOp,
    /// The run issued no operation on a brief that allows it, but gave no reason.
    #[error("no change was made and no reason was given")]
    NoChangeUnexplained,
    /// The host's validator refuses the result.
    #[error("the result does not validate: {0}")]
    Invalid(String),
    /// The host named no section to keep, so the section rule cannot be checked.
    #[error("no required section was named")]
    NoRequiredSections,
    /// A required section is gone.
    #[error("required section `{0}` is missing")]
    MissingSection(String),
    /// The host measured no colour pair, so the contrast rule cannot be checked.
    #[error("no contrast was measured")]
    NoContrast,
    /// A colour pair is below the minimum, or its ratio is not a contrast ratio.
    #[error("contrast of {pair} is {ratio}, below the minimum or not a ratio from 1 to 21")]
    Contrast {
        /// The pair.
        pair: String,
        /// Its reported ratio.
        ratio: f64,
    },
    /// A rule of the brief's own does not hold.
    #[error("rule {rule} of the brief does not hold: {why}")]
    Expectation {
        /// The rule's index in the brief's `expect`.
        rule: usize,
        /// What the rule found instead.
        why: String,
    },
}

/// The structural acceptance check.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Structural {
    /// The least contrast every pair must have.
    pub min_contrast: f64,
}

impl Default for Structural {
    fn default() -> Self {
        Self {
            min_contrast: AA_CONTRAST,
        }
    }
}

impl Structural {
    /// Whether `out` passes on `brief`, and if not, why.
    ///
    /// A run with no valid operation passes only when the brief sets `no_change_ok`, the run issued no operation at
    /// all (a run whose operations all failed tried to change something) and the proposal states a non-blank
    /// `no_change_reason`; the other rules then apply to the unchanged site. A run with a valid operation fails every
    /// `no_change_kind` rule, whatever kind it declared.
    ///
    /// # Errors
    /// The first [`Rejection`] that applies.
    pub fn check(&self, brief: &Brief, out: &HarnessOutput) -> Result<(), Rejection> {
        let p: Proposal = serde_json::from_str(&out.artifact)
            .map_err(|e| Rejection::Unreadable(e.to_string()))?;
        readable(&p)?;
        if out.valid_ops == 0 {
            if !brief.no_change_ok || out.total_ops > 0 {
                return Err(Rejection::NoValidOp);
            }
            if p.no_change_reason
                .as_deref()
                .is_none_or(|r| r.trim().is_empty())
            {
                return Err(Rejection::NoChangeUnexplained);
            }
        }
        self.host_rules(&p)?;
        for (rule, e) in brief.expect.iter().enumerate() {
            // A `no_change_kind` rule asks for a no-op: a run that changed the site fails it whatever it declared,
            // since the proposal alone cannot show the change (only `out`'s operation count does).
            if let Some(kind) = e.no_change_kind
                && out.valid_ops > 0
            {
                return Err(Rejection::Expectation {
                    rule,
                    why: format!(
                        "the run changed the site ({} operations); the brief expects a `{}` no-change answer",
                        out.valid_ops,
                        crate::expect::kind_name(kind)
                    ),
                });
            }
            e.holds(&p)
                .map_err(|why| Rejection::Expectation { rule, why })?;
        }
        Ok(())
    }

    /// Whether `p` passes the site's own rules: a version this crate reads, no validator error, every required
    /// section kept, every colour pair at the minimum contrast. No brief is read, so neither the no-op rules nor a
    /// brief's `expect` rules apply: this is the check a run may make on its own draft, where a brief's rubric must
    /// never reach the model. [`Structural::check`] applies the same rules in the same order.
    ///
    /// # Errors
    /// The first [`Rejection`] that applies; never [`Rejection::NoValidOp`], [`Rejection::NoChangeUnexplained`] or
    /// [`Rejection::Expectation`].
    pub fn check_site(&self, p: &Proposal) -> Result<(), Rejection> {
        readable(p)?;
        self.host_rules(p)
    }

    /// The host's rules: validator, sections, contrast.
    fn host_rules(&self, p: &Proposal) -> Result<(), Rejection> {
        if let Some(e) = p.errors.first() {
            return Err(Rejection::Invalid(e.clone()));
        }
        if p.required_sections.is_empty() {
            return Err(Rejection::NoRequiredSections);
        }
        if let Some(s) = p.required_sections.iter().find(|s| !p.sections.contains(s)) {
            return Err(Rejection::MissingSection(s.clone()));
        }
        if p.contrast.is_empty() {
            return Err(Rejection::NoContrast);
        }
        // A range check, so a NaN fails it too.
        if let Some(c) = p
            .contrast
            .iter()
            .find(|c| !(self.min_contrast..=21.0).contains(&c.ratio) || c.ratio < 1.0)
        {
            return Err(Rejection::Contrast {
                pair: c.pair.clone(),
                ratio: c.ratio,
            });
        }
        Ok(())
    }
}

/// Whether `p` is a version this crate reads, with no field from a later version.
fn readable(p: &Proposal) -> Result<(), Rejection> {
    if p.proposal == 0 || p.proposal > PROPOSAL_VERSION {
        return Err(Rejection::Unreadable(format!(
            "version {}, this crate reads 1 to {PROPOSAL_VERSION}",
            p.proposal
        )));
    }
    if p.proposal < 2 && p.no_change_reason.is_some() {
        return Err(Rejection::Unreadable(format!(
            "version {} has no `no_change_reason` (it came in version 2)",
            p.proposal
        )));
    }
    if p.proposal < 3 && p.tokens.is_some() {
        return Err(Rejection::Unreadable(format!(
            "version {} has no `tokens` (they came in version 3)",
            p.proposal
        )));
    }
    if p.proposal < 4 && p.no_change_kind.is_some() {
        return Err(Rejection::Unreadable(format!(
            "version {} has no `no_change_kind` (it came in version 4)",
            p.proposal
        )));
    }
    Ok(())
}

impl Acceptance for Structural {
    fn handles(&self, check: &str) -> bool {
        check == STRUCTURAL
    }

    fn verdict(&self, brief: &Brief, out: &HarnessOutput) -> AcceptanceVerdict {
        AcceptanceVerdict::accepted_if(self.check(brief, out).is_ok())
    }
}
