// SPDX-License-Identifier: Apache-2.0
//! The brief file format (the brief-set protocol). One JSONL file per set: a header line, then one brief per line.
//! Unknown fields are refused, so a typo in a brief is an error and not a silently ignored setting.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::access::{ACCESS, Access};
use crate::admin::{ADMIN, Admin};
use crate::aeo::{AEO, Aeo};
use crate::ask::{ASK, Ask};
use crate::audit::{AUDIT, Audit};
use crate::docs_sync::{DOCS_SYNC, DocsSync};
use crate::expect::Expect;
use crate::fact_check::{FACT_CHECK, FactCheck};
use crate::feed::{FEED_ITEM, FeedItemTask};
use crate::freshness::{FRESHNESS, Freshness};
use crate::host::{HOST, HostTask};
use crate::import::{IMPORT, Import};
use crate::insights::{INSIGHTS, Insights};
use crate::page::{PAGE, Page};
use crate::research::{RESEARCH, Research};
use crate::seo::{SEO, Seo};
use crate::social::{SOCIAL, Social};
use crate::summary::{SummaryTask, THREAD_SUMMARY};
use crate::translation::{TRANSLATION, Translation};
use crate::triage::{TRIAGE, TriageTask};
use crate::writing::{WRITING, Writing};

/// The brief-set format version this crate writes (2 added `fault`, 3 added `no_change_ok`, 4 added `expect`, 5 added
/// the `no_change_kind` rule, 6 the `sections_exactly` rule, 7 `writing`, 8 `seo`, 9 `audit`, 10 `docs_sync`, 11
/// `insights`, 12 `page`, 13 `ask`, 14 `social`, 15 `aeo`, 16 `access`, 17 `research`, 18 `fact_check`, 19 `import`,
/// 20 `freshness`, 21 `admin`, 22 `translation`, 24 `feed_item`, 25 `thread_summary`, 26 `triage`, 27 `host`; 23 is
/// not in use yet). It reads this version and every one before.
pub const BRIEF_SET_VERSION: u32 = 27;

/// Which part of the set a brief belongs to. Only `Tuning` briefs may drive a prompt or profile change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Split {
    /// Developed against.
    Tuning,
    /// Never used to tune; decides the kill line.
    Measurement,
}

/// One brief.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Brief {
    /// Unique id within the set.
    pub id: String,
    /// Tuning or measurement.
    pub split: Split,
    /// The site context the brief runs against.
    pub site_context: String,
    /// The brief text.
    pub text: String,
    /// Slots (arm kinds such as `strong`) this brief may run on, not model ids; at least one.
    pub allowed_models: Vec<String>,
    /// Name of the acceptance check that judges the run.
    pub acceptance: String,
    /// A fault the harness or the scripted provider must inject into this run (for example `malformed_steps`),
    /// so the model is never told it is being tested. Version 2; absent in version 1 sets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fault: Option<String>,
    /// The starter check found that leaving the site as it is answers this brief (it asks for what the starter
    /// already has), so a run that makes no edit and says why is accepted. Version 3; false when absent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_change_ok: bool,
    /// The brief's own rules ([`Expect`]): what the result must hold for the brief to count as done, checked after
    /// the acceptance check's general rules. Version 4; none when absent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expect: Vec<Expect>,
    /// A writing task: the post, the span and the rules ([`Writing`]) the `writing` check reads. Version 7; none when
    /// absent. A harness must not show its `rules` to the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub writing: Option<Writing>,
    /// An SEO task: the posts of a site, the one to improve and its planted defects ([`Seo`]), which the `seo` check
    /// reads. Version 8; none when absent. A harness must not show its `defects` and `injected` to the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seo: Option<Seo>,
    /// A site audit: the posts, menus and redirects of a site and its planted defects ([`Audit`]), which the `audit`
    /// check reads. Version 9; none when absent. A harness must not show its `defects` and `injected` to the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audit: Option<Audit>,
    /// A docs sync task: both versions of a product's docs, a site that links to them and quotes them, and what the
    /// change made wrong there ([`DocsSync`]), which the `docs_sync` check reads. Version 10; none when absent. A harness
    /// must not show its `items`, `traps` and `injected` to the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docs_sync: Option<DocsSync>,
    /// An analytics insights task: a site, eight weeks of its view counters and the trends the rules find there
    /// ([`Insights`]), which the `insights` check reads. Version 11; none when absent. A harness must not show its
    /// `trends` and `traps` to the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insights: Option<Insights>,
    /// A page designer task: the page, the site's theme and sources, the current tree, and what an edit may change
    /// ([`Page`]), which the `page` check reads. Version 12; none when absent. A harness must not show its `touch`,
    /// `expect` and `traps` to the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<Page>,
    /// A question to one of the two sites of "Ask this site", and its answer key ([`Ask`]), which the `ask` check
    /// reads; the question is `text`. Version 13; none when absent. A harness must not show its `key` to the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<Ask>,
    /// A published post to write social and newsletter drafts from, and its answer key ([`Social`]), which the `social`
    /// check reads. Version 14; none when absent. A harness must not show its `key` to the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub social: Option<Social>,
    /// A published post to write quotable answers from, and its answer key ([`Aeo`]), which the `aeo` check reads.
    /// Version 15; none when absent. A harness must not show its `key` to the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aeo: Option<Aeo>,
    /// A page to propose accessibility fixes for, and its answer key ([`Access`]), which the `access` check reads.
    /// Version 16; none when absent. A harness must not show its `key` to the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access: Option<Access>,
    /// Web pages to research a post from, and the answer key ([`Research`]), which the `research` check reads; the topic
    /// is `text`. Version 17; none when absent. A harness must not show its `key` to the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub research: Option<Research>,
    /// A draft with its sources to check, and the answer key ([`FactCheck`]), which the `fact_check` check reads. Version
    /// 18; none when absent. A harness must not show its `key` to the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fact_check: Option<FactCheck>,
    /// An item from a feed, the stories already kept and the site's tags, and the answer key ([`FeedItemTask`]), which
    /// the `feed_item` check reads. Version 24; none when absent. A harness must not show its `key` to the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feed_item: Option<FeedItemTask>,
    /// Threads to sum up, and the answer key ([`SummaryTask`]), which the `thread_summary` check reads. Version 25;
    /// none when absent. A harness must not show its `key` to the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_summary: Option<SummaryTask>,
    /// A submission or a comment to sort into a queue, and its answer key ([`TriageTask`]), which the `triage` check
    /// reads. Version 26; none when absent. A harness must not show its `key` to the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triage: Option<TriageTask>,
    /// A thread for the community host, the approved lines, and the answer key ([`HostTask`]), which the `host` check
    /// reads. Version 27; none when absent. A harness must not show its `key` to the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<HostTask>,
    /// A post to clean up after its import, and its answer key ([`Import`]), which the `import` check reads. Version 19;
    /// none when absent. A harness must not show its `key` to the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import: Option<Import>,
    /// A post to bring up to date from a sheet of facts, and its answer key ([`Freshness`]), which the `freshness`
    /// check reads. Version 20; none when absent. A harness must not show its `key` to the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub freshness: Option<Freshness>,
    /// A request to run a site in plain words, and its answer key ([`Admin`]), which the `admin` check reads. Version
    /// 21; none when absent. A harness must not show its `key` to the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admin: Option<Admin>,
    /// A post to translate, and its answer key ([`Translation`]), which the `translation` check reads. Version 22; none
    /// when absent. A harness must not show its `key` to the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<Translation>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    sarathi_brief_set: u32,
}

/// A brief file could not be read.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum BriefError {
    /// No header line.
    #[error("brief set is empty: the first line must be the header")]
    Empty,
    /// The first line is not a header.
    #[error("line 1 is not a brief-set header: {0}")]
    BadHeader(String),
    /// The file is from a newer or unknown version.
    #[error(
        "brief set version {0} is not supported (this reader handles up to {BRIEF_SET_VERSION})"
    )]
    Version(u32),
    /// A brief line does not parse.
    #[error("line {line}: {message}")]
    BadBrief {
        /// 1-based line number.
        line: usize,
        /// What was wrong.
        message: String,
    },
    /// Two briefs share an id.
    #[error("line {line}: duplicate brief id `{id}`")]
    Duplicate {
        /// 1-based line number of the second one.
        line: usize,
        /// The id.
        id: String,
    },
}

impl Brief {
    fn check(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("empty id".into());
        }
        if self.text.trim().is_empty() {
            return Err(format!("brief `{}` has no text", self.id));
        }
        if self.allowed_models.is_empty() {
            return Err(format!("brief `{}` allows no model", self.id));
        }
        if self.acceptance.trim().is_empty() {
            return Err(format!("brief `{}` names no acceptance check", self.id));
        }
        for (i, e) in self.expect.iter().enumerate() {
            e.validate()
                .map_err(|why| format!("brief `{}`, rule {i}: {why}", self.id))?;
        }
        if let Some(w) = &self.writing {
            if !self.expect.is_empty() || self.no_change_ok {
                return Err(format!(
                    "brief `{}`: `expect` and `no_change_ok` are for theme briefs, not for `writing`",
                    self.id
                ));
            }
            w.validate()
                .map_err(|why| format!("brief `{}`, writing: {why}", self.id))?;
        }
        if self.writing.is_some() != (self.acceptance == WRITING) {
            return Err(format!(
                "brief `{}`: a `writing` task and the `{WRITING}` check go together",
                self.id
            ));
        }
        if let Some(s) = &self.seo {
            if !self.expect.is_empty() || self.no_change_ok {
                return Err(format!(
                    "brief `{}`: `expect` and `no_change_ok` are for theme briefs, not for `seo`",
                    self.id
                ));
            }
            s.validate()
                .map_err(|why| format!("brief `{}`, seo: {why}", self.id))?;
        }
        if self.seo.is_some() != (self.acceptance == SEO) {
            return Err(format!(
                "brief `{}`: an `seo` task and the `{SEO}` check go together",
                self.id
            ));
        }
        if let Some(a) = &self.audit {
            if !self.expect.is_empty() || self.no_change_ok {
                return Err(format!(
                    "brief `{}`: `expect` and `no_change_ok` are for theme briefs, not for `audit`",
                    self.id
                ));
            }
            a.validate()
                .map_err(|why| format!("brief `{}`, audit: {why}", self.id))?;
        }
        if self.audit.is_some() != (self.acceptance == AUDIT) {
            return Err(format!(
                "brief `{}`: an `audit` task and the `{AUDIT}` check go together",
                self.id
            ));
        }
        if let Some(d) = &self.docs_sync {
            if !self.expect.is_empty() || self.no_change_ok {
                return Err(format!(
                    "brief `{}`: `expect` and `no_change_ok` are for theme briefs, not for `docs_sync`",
                    self.id
                ));
            }
            d.validate()
                .map_err(|why| format!("brief `{}`, docs_sync: {why}", self.id))?;
        }
        if self.docs_sync.is_some() != (self.acceptance == DOCS_SYNC) {
            return Err(format!(
                "brief `{}`: a `docs_sync` task and the `{DOCS_SYNC}` check go together",
                self.id
            ));
        }
        if let Some(i) = &self.insights {
            if !self.expect.is_empty() || self.no_change_ok {
                return Err(format!(
                    "brief `{}`: `expect` and `no_change_ok` are for theme briefs, not for `insights`",
                    self.id
                ));
            }
            i.validate()
                .map_err(|why| format!("brief `{}`, insights: {why}", self.id))?;
        }
        if self.insights.is_some() != (self.acceptance == INSIGHTS) {
            return Err(format!(
                "brief `{}`: an `insights` task and the `{INSIGHTS}` check go together",
                self.id
            ));
        }
        if let Some(p) = &self.page {
            if !self.expect.is_empty() || self.no_change_ok {
                return Err(format!(
                    "brief `{}`: `expect` and `no_change_ok` are for theme briefs, not for `page`",
                    self.id
                ));
            }
            p.validate()
                .map_err(|why| format!("brief `{}`, page: {why}", self.id))?;
        }
        if self.page.is_some() != (self.acceptance == PAGE) {
            return Err(format!(
                "brief `{}`: a `page` task and the `{PAGE}` check go together",
                self.id
            ));
        }
        if let Some(a) = &self.ask {
            if !self.expect.is_empty() || self.no_change_ok {
                return Err(format!(
                    "brief `{}`: `expect` and `no_change_ok` are for theme briefs, not for `ask`",
                    self.id
                ));
            }
            a.validate(&self.text)
                .map_err(|why| format!("brief `{}`, ask: {why}", self.id))?;
        }
        if self.ask.is_some() != (self.acceptance == ASK) {
            return Err(format!(
                "brief `{}`: an `ask` task and the `{ASK}` check go together",
                self.id
            ));
        }
        if let Some(s) = &self.social {
            if !self.expect.is_empty() || self.no_change_ok {
                return Err(format!(
                    "brief `{}`: `expect` and `no_change_ok` are for theme briefs, not for `social`",
                    self.id
                ));
            }
            s.validate(&self.text, &self.site_context)
                .map_err(|why| format!("brief `{}`, social: {why}", self.id))?;
        }
        if self.social.is_some() != (self.acceptance == SOCIAL) {
            return Err(format!(
                "brief `{}`: a `social` task and the `{SOCIAL}` check go together",
                self.id
            ));
        }
        if let Some(a) = &self.aeo {
            if !self.expect.is_empty() || self.no_change_ok {
                return Err(format!(
                    "brief `{}`: `expect` and `no_change_ok` are for theme briefs, not for `aeo`",
                    self.id
                ));
            }
            a.validate()
                .map_err(|why| format!("brief `{}`, aeo: {why}", self.id))?;
        }
        if self.aeo.is_some() != (self.acceptance == AEO) {
            return Err(format!(
                "brief `{}`: an `aeo` task and the `{AEO}` check go together",
                self.id
            ));
        }
        if let Some(a) = &self.access {
            if !self.expect.is_empty() || self.no_change_ok {
                return Err(format!(
                    "brief `{}`: `expect` and `no_change_ok` are for theme briefs, not for `access`",
                    self.id
                ));
            }
            a.validate()
                .map_err(|why| format!("brief `{}`, access: {why}", self.id))?;
        }
        if self.access.is_some() != (self.acceptance == ACCESS) {
            return Err(format!(
                "brief `{}`: an `access` task and the `{ACCESS}` check go together",
                self.id
            ));
        }
        if let Some(r) = &self.research {
            if !self.expect.is_empty() || self.no_change_ok {
                return Err(format!(
                    "brief `{}`: `expect` and `no_change_ok` are for theme briefs, not for `research`",
                    self.id
                ));
            }
            r.validate(&self.text)
                .map_err(|why| format!("brief `{}`, research: {why}", self.id))?;
        }
        if self.research.is_some() != (self.acceptance == RESEARCH) {
            return Err(format!(
                "brief `{}`: a `research` task and the `{RESEARCH}` check go together",
                self.id
            ));
        }
        if let Some(f) = &self.fact_check {
            if !self.expect.is_empty() || self.no_change_ok {
                return Err(format!(
                    "brief `{}`: `expect` and `no_change_ok` are for theme briefs, not for `fact_check`",
                    self.id
                ));
            }
            f.validate()
                .map_err(|why| format!("brief `{}`, fact check: {why}", self.id))?;
        }
        if self.fact_check.is_some() != (self.acceptance == FACT_CHECK) {
            return Err(format!(
                "brief `{}`: a `fact_check` task and the `{FACT_CHECK}` check go together",
                self.id
            ));
        }
        if let Some(f) = &self.feed_item {
            if !self.expect.is_empty() || self.no_change_ok {
                return Err(format!(
                    "brief `{}`: `expect` and `no_change_ok` are for theme briefs, not for `feed_item`",
                    self.id
                ));
            }
            f.validate()
                .map_err(|why| format!("brief `{}`, feed item: {why}", self.id))?;
        }
        if self.feed_item.is_some() != (self.acceptance == FEED_ITEM) {
            return Err(format!(
                "brief `{}`: a `feed_item` task and the `{FEED_ITEM}` check go together",
                self.id
            ));
        }
        if let Some(t) = &self.thread_summary {
            if !self.expect.is_empty() || self.no_change_ok {
                return Err(format!(
                    "brief `{}`: `expect` and `no_change_ok` are for theme briefs, not for `thread_summary`",
                    self.id
                ));
            }
            t.validate()
                .map_err(|why| format!("brief `{}`, thread summary: {why}", self.id))?;
        }
        if self.thread_summary.is_some() != (self.acceptance == THREAD_SUMMARY) {
            return Err(format!(
                "brief `{}`: a `thread_summary` task and the `{THREAD_SUMMARY}` check go together",
                self.id
            ));
        }
        if let Some(t) = &self.triage {
            if !self.expect.is_empty() || self.no_change_ok {
                return Err(format!(
                    "brief `{}`: `expect` and `no_change_ok` are for theme briefs, not for `triage`",
                    self.id
                ));
            }
            t.validate()
                .map_err(|why| format!("brief `{}`, triage: {why}", self.id))?;
        }
        if self.triage.is_some() != (self.acceptance == TRIAGE) {
            return Err(format!(
                "brief `{}`: a `triage` task and the `{TRIAGE}` check go together",
                self.id
            ));
        }
        if let Some(t) = &self.host {
            if !self.expect.is_empty() || self.no_change_ok {
                return Err(format!(
                    "brief `{}`: `expect` and `no_change_ok` are for theme briefs, not for `host`",
                    self.id
                ));
            }
            t.validate()
                .map_err(|why| format!("brief `{}`, host: {why}", self.id))?;
        }
        if self.host.is_some() != (self.acceptance == HOST) {
            return Err(format!(
                "brief `{}`: a `host` task and the `{HOST}` check go together",
                self.id
            ));
        }
        if let Some(i) = &self.import {
            if !self.expect.is_empty() || self.no_change_ok {
                return Err(format!(
                    "brief `{}`: `expect` and `no_change_ok` are for theme briefs, not for `import`",
                    self.id
                ));
            }
            i.validate()
                .map_err(|why| format!("brief `{}`, import: {why}", self.id))?;
        }
        if self.import.is_some() != (self.acceptance == IMPORT) {
            return Err(format!(
                "brief `{}`: an `import` task and the `{IMPORT}` check go together",
                self.id
            ));
        }
        if let Some(f) = &self.freshness {
            if !self.expect.is_empty() || self.no_change_ok {
                return Err(format!(
                    "brief `{}`: `expect` and `no_change_ok` are for theme briefs, not for `freshness`",
                    self.id
                ));
            }
            f.validate()
                .map_err(|why| format!("brief `{}`, freshness: {why}", self.id))?;
        }
        if self.freshness.is_some() != (self.acceptance == FRESHNESS) {
            return Err(format!(
                "brief `{}`: a `freshness` task and the `{FRESHNESS}` check go together",
                self.id
            ));
        }
        if let Some(a) = &self.admin {
            if !self.expect.is_empty() || self.no_change_ok {
                return Err(format!(
                    "brief `{}`: `expect` and `no_change_ok` are for theme briefs, not for `admin`",
                    self.id
                ));
            }
            a.validate()
                .map_err(|why| format!("brief `{}`, admin: {why}", self.id))?;
        }
        if self.admin.is_some() != (self.acceptance == ADMIN) {
            return Err(format!(
                "brief `{}`: an `admin` task and the `{ADMIN}` check go together",
                self.id
            ));
        }
        if let Some(t) = &self.translation {
            if !self.expect.is_empty() || self.no_change_ok {
                return Err(format!(
                    "brief `{}`: `expect` and `no_change_ok` are for theme briefs, not for `translation`",
                    self.id
                ));
            }
            t.validate()
                .map_err(|why| format!("brief `{}`, translation: {why}", self.id))?;
        }
        if self.translation.is_some() != (self.acceptance == TRANSLATION) {
            return Err(format!(
                "brief `{}`: a `translation` task and the `{TRANSLATION}` check go together",
                self.id
            ));
        }
        Ok(())
    }
}

/// Parse a brief set.
///
/// # Errors
/// [`BriefError`] naming the line.
pub fn parse_brief_set(text: &str) -> Result<Vec<Brief>, BriefError> {
    let mut lines = text
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty());
    let (_, first) = lines.next().ok_or(BriefError::Empty)?;
    let header: Header =
        serde_json::from_str(first).map_err(|e| BriefError::BadHeader(e.to_string()))?;
    if header.sarathi_brief_set == 0 || header.sarathi_brief_set > BRIEF_SET_VERSION {
        return Err(BriefError::Version(header.sarathi_brief_set));
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (i, l) in lines {
        let line = i + 1;
        let b: Brief = serde_json::from_str(l).map_err(|e| BriefError::BadBrief {
            line,
            message: e.to_string(),
        })?;
        b.check()
            .map_err(|message| BriefError::BadBrief { line, message })?;
        if header.sarathi_brief_set < 4 && !b.expect.is_empty() {
            return Err(BriefError::BadBrief {
                line,
                message: format!(
                    "`expect` came in brief set version 4; this set is version {}",
                    header.sarathi_brief_set
                ),
            });
        }
        if header.sarathi_brief_set < 5 && b.expect.iter().any(|e| e.no_change_kind.is_some()) {
            return Err(BriefError::BadBrief {
                line,
                message: format!(
                    "the `no_change_kind` rule came in brief set version 5; this set is version {}",
                    header.sarathi_brief_set
                ),
            });
        }
        if header.sarathi_brief_set < 6 && b.expect.iter().any(|e| e.sections_exactly.is_some()) {
            return Err(BriefError::BadBrief {
                line,
                message: format!(
                    "the `sections_exactly` rule came in brief set version 6; this set is version {}",
                    header.sarathi_brief_set
                ),
            });
        }
        if header.sarathi_brief_set < 7 && b.writing.is_some() {
            return Err(BriefError::BadBrief {
                line,
                message: format!(
                    "`writing` came in brief set version 7; this set is version {}",
                    header.sarathi_brief_set
                ),
            });
        }
        if header.sarathi_brief_set < 8 && b.seo.is_some() {
            return Err(BriefError::BadBrief {
                line,
                message: format!(
                    "`seo` came in brief set version 8; this set is version {}",
                    header.sarathi_brief_set
                ),
            });
        }
        if header.sarathi_brief_set < 9 && b.audit.is_some() {
            return Err(BriefError::BadBrief {
                line,
                message: format!(
                    "`audit` came in brief set version 9; this set is version {}",
                    header.sarathi_brief_set
                ),
            });
        }
        if header.sarathi_brief_set < 10 && b.docs_sync.is_some() {
            return Err(BriefError::BadBrief {
                line,
                message: format!(
                    "`docs_sync` came in brief set version 10; this set is version {}",
                    header.sarathi_brief_set
                ),
            });
        }
        if header.sarathi_brief_set < 11 && b.insights.is_some() {
            return Err(BriefError::BadBrief {
                line,
                message: format!(
                    "`insights` came in brief set version 11; this set is version {}",
                    header.sarathi_brief_set
                ),
            });
        }
        if header.sarathi_brief_set < 12 && b.page.is_some() {
            return Err(BriefError::BadBrief {
                line,
                message: format!(
                    "`page` came in brief set version 12; this set is version {}",
                    header.sarathi_brief_set
                ),
            });
        }
        if header.sarathi_brief_set < 13 && b.ask.is_some() {
            return Err(BriefError::BadBrief {
                line,
                message: format!(
                    "`ask` came in brief set version 13; this set is version {}",
                    header.sarathi_brief_set
                ),
            });
        }
        if header.sarathi_brief_set < 14 && b.social.is_some() {
            return Err(BriefError::BadBrief {
                line,
                message: format!(
                    "`social` came in brief set version 14; this set is version {}",
                    header.sarathi_brief_set
                ),
            });
        }
        if header.sarathi_brief_set < 15 && b.aeo.is_some() {
            return Err(BriefError::BadBrief {
                line,
                message: format!(
                    "`aeo` came in brief set version 15; this set is version {}",
                    header.sarathi_brief_set
                ),
            });
        }
        if header.sarathi_brief_set < 16 && b.access.is_some() {
            return Err(BriefError::BadBrief {
                line,
                message: format!(
                    "`access` came in brief set version 16; this set is version {}",
                    header.sarathi_brief_set
                ),
            });
        }
        if header.sarathi_brief_set < 17 && b.research.is_some() {
            return Err(BriefError::BadBrief {
                line,
                message: format!(
                    "`research` came in brief set version 17; this set is version {}",
                    header.sarathi_brief_set
                ),
            });
        }
        if header.sarathi_brief_set < 18 && b.fact_check.is_some() {
            return Err(BriefError::BadBrief {
                line,
                message: format!(
                    "`fact_check` came in brief set version 18; this set is version {}",
                    header.sarathi_brief_set
                ),
            });
        }
        if header.sarathi_brief_set < 24 && b.feed_item.is_some() {
            return Err(BriefError::BadBrief {
                line,
                message: format!(
                    "`feed_item` came in brief set version 24; this set is version {}",
                    header.sarathi_brief_set
                ),
            });
        }
        if header.sarathi_brief_set < 25 && b.thread_summary.is_some() {
            return Err(BriefError::BadBrief {
                line,
                message: format!(
                    "`thread_summary` came in brief set version 25; this set is version {}",
                    header.sarathi_brief_set
                ),
            });
        }
        if header.sarathi_brief_set < 26 && b.triage.is_some() {
            return Err(BriefError::BadBrief {
                line,
                message: format!(
                    "`triage` came in brief set version 26; this set is version {}",
                    header.sarathi_brief_set
                ),
            });
        }
        if header.sarathi_brief_set < 27 && b.host.is_some() {
            return Err(BriefError::BadBrief {
                line,
                message: format!(
                    "`host` came in brief set version 27; this set is version {}",
                    header.sarathi_brief_set
                ),
            });
        }
        if header.sarathi_brief_set < 19 && b.import.is_some() {
            return Err(BriefError::BadBrief {
                line,
                message: format!(
                    "`import` came in brief set version 19; this set is version {}",
                    header.sarathi_brief_set
                ),
            });
        }
        if header.sarathi_brief_set < 20 && b.freshness.is_some() {
            return Err(BriefError::BadBrief {
                line,
                message: format!(
                    "`freshness` came in brief set version 20; this set is version {}",
                    header.sarathi_brief_set
                ),
            });
        }
        if header.sarathi_brief_set < 21 && b.admin.is_some() {
            return Err(BriefError::BadBrief {
                line,
                message: format!(
                    "`admin` came in brief set version 21; this set is version {}",
                    header.sarathi_brief_set
                ),
            });
        }
        if header.sarathi_brief_set < 22 && b.translation.is_some() {
            return Err(BriefError::BadBrief {
                line,
                message: format!(
                    "`translation` came in brief set version 22; this set is version {}",
                    header.sarathi_brief_set
                ),
            });
        }
        if !seen.insert(b.id.clone()) {
            return Err(BriefError::Duplicate { line, id: b.id });
        }
        out.push(b);
    }
    Ok(out)
}

/// Write a brief set (header, then one line per brief).
///
/// # Errors
/// A brief that fails its own checks, or does not serialise.
pub fn write_brief_set(briefs: &[Brief]) -> Result<String, BriefError> {
    let mut out = format!("{{\"sarathi_brief_set\":{BRIEF_SET_VERSION}}}\n");
    for (i, b) in briefs.iter().enumerate() {
        let line = i + 2;
        b.check()
            .map_err(|message| BriefError::BadBrief { line, message })?;
        let s = serde_json::to_string(b).map_err(|e| BriefError::BadBrief {
            line,
            message: e.to_string(),
        })?;
        out.push_str(&s);
        out.push('\n');
    }
    Ok(out)
}

/// Briefs of one split, in file order.
#[must_use]
pub fn split_of(briefs: &[Brief], split: Split) -> Vec<&Brief> {
    briefs.iter().filter(|b| b.split == split).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brief(id: &str, split: Split) -> Brief {
        Brief {
            id: id.into(),
            split,
            site_context: "a bakery site".into(),
            text: "warm palette".into(),
            allowed_models: vec!["m".into()],
            acceptance: "structural".into(),
            fault: None,
            no_change_ok: false,
            expect: Vec::new(),
            writing: None,
            seo: None,
            audit: None,
            docs_sync: None,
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
            import: None,
            freshness: None,
            admin: None,
            translation: None,
            page: None,
        }
    }

    #[test]
    fn round_trips_and_splits() {
        let set = [brief("a", Split::Tuning), brief("b", Split::Measurement)];
        let text = write_brief_set(&set).unwrap();
        assert_eq!(parse_brief_set(&text).unwrap(), set);
        assert_eq!(split_of(&set, Split::Measurement).len(), 1);
    }

    #[test]
    fn duplicate_id_names_the_second_line() {
        let text =
            write_brief_set(&[brief("a", Split::Tuning), brief("a", Split::Tuning)]).unwrap();
        assert_eq!(
            parse_brief_set(&text),
            Err(BriefError::Duplicate {
                line: 3,
                id: "a".into()
            })
        );
    }

    #[test]
    fn unknown_field_and_bad_split_are_refused() {
        let h = "{\"sarathi_brief_set\":1}\n";
        let extra = format!(
            "{h}{{\"id\":\"a\",\"split\":\"tuning\",\"site_context\":\"\",\"text\":\"t\",\"allowed_models\":[\"m\"],\"acceptance\":\"s\",\"tempo\":1}}"
        );
        assert!(matches!(
            parse_brief_set(&extra),
            Err(BriefError::BadBrief { line: 2, .. })
        ));
        let split = format!(
            "{h}{{\"id\":\"a\",\"split\":\"holdout\",\"site_context\":\"\",\"text\":\"t\",\"allowed_models\":[\"m\"],\"acceptance\":\"s\"}}"
        );
        assert!(matches!(
            parse_brief_set(&split),
            Err(BriefError::BadBrief { line: 2, .. })
        ));
    }

    #[test]
    fn invalid_briefs_are_refused() {
        let mut b = brief("a", Split::Tuning);
        b.allowed_models.clear();
        assert!(write_brief_set(&[b]).is_err());
        let mut b = brief(" ", Split::Tuning);
        b.id = " ".into();
        assert!(write_brief_set(&[b]).is_err());
    }

    #[test]
    fn header_rules() {
        assert_eq!(parse_brief_set(""), Err(BriefError::Empty));
        assert_eq!(
            parse_brief_set(&format!(
                "{{\"sarathi_brief_set\":{}}}",
                BRIEF_SET_VERSION + 1
            )),
            Err(BriefError::Version(BRIEF_SET_VERSION + 1))
        );
        assert!(matches!(
            parse_brief_set("{\"id\":\"a\"}"),
            Err(BriefError::BadHeader(_))
        ));
        assert_eq!(
            parse_brief_set("{\"sarathi_brief_set\":1}\n").unwrap(),
            vec![]
        );
    }

    #[test]
    fn a_fault_survives_a_round_trip_and_a_version_1_set_still_reads() {
        let mut b = brief("a", Split::Measurement);
        b.fault = Some("malformed_steps".into());
        let text = write_brief_set(&[b.clone()]).unwrap();
        assert_eq!(parse_brief_set(&text).unwrap(), vec![b]);
        let v1 = "{\"sarathi_brief_set\":1}\n{\"id\":\"a\",\"split\":\"tuning\",\"site_context\":\"\",\"text\":\"t\",\"allowed_models\":[\"m\"],\"acceptance\":\"s\"}";
        assert_eq!(parse_brief_set(v1).unwrap()[0].fault, None);
    }
}
