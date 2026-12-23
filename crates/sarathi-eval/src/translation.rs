// SPDX-License-Identifier: Apache-2.0
//! Translation: a post in another language, part by part.
//!
//! The host splits the post into parts (title, description and each text of a block) and gives the model only those.
//! The model returns one text for each part. The host puts them back into a copy of the post, so no block can be lost
//! or moved. [`TranslationCheck`] judges the texts with the key, which no run sees.
//!
//! First come the guards, which no run may break: a part that is missing, there twice or not asked for, and a number,
//! an address, a piece of code or a name that changed. Then every part must be translated, keep its inline tags, use
//! the terms of the glossary and point at the translated posts.
//!
//! Whether a text reads well is for a person to say; see `evals/vyasa/translation/README.md`.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::iter::Sum;

use serde::{Deserialize, Serialize};

use crate::brief::Brief;
use crate::runner::{Acceptance, AcceptanceVerdict, HarnessOutput};

/// Version of the [`TranslationDraft`] artifact this crate reads.
pub const TRANSLATION_DRAFT_VERSION: u32 = 1;

/// The name of the acceptance check.
pub const TRANSLATION: &str = "translation";

/// The share of the parts that must be right, over the whole set, in percent.
pub const FLOOR_PERCENT: usize = 90;

/// The longest artifact that is read.
pub const ARTIFACT_BYTES_MAX: usize = 256 * 1024;

/// How many notes for the editor a draft may have.
pub const NOTES_MAX: usize = 5;

/// What a part of a post is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartKind {
    /// The title of the post.
    Title,
    /// Its description for search engines.
    Description,
    /// A heading.
    Heading,
    /// A paragraph or a quotation.
    Text,
    /// An item of a list.
    Item,
    /// A cell of a table.
    Cell,
    /// The caption of an image.
    Caption,
    /// The text that stands in for an image.
    Alt,
}

/// One text of the post, with its inline HTML.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    /// The name of the part, which the draft repeats.
    pub id: String,
    /// What it is.
    pub kind: PartKind,
    /// The text in the source language.
    pub text: String,
}

/// Something between the parts that no translation touches, such as a code block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fixed {
    /// The part it comes after.
    pub after: String,
    /// What it holds.
    pub text: String,
}

/// One entry of the site's glossary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Term {
    /// The term in the source language.
    pub source: String,
    /// The term to use for it. The same as `source` when it stays as it is.
    pub target: String,
}

/// A part that did not change since it was translated. The run sees it and leaves it out of its answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unchanged {
    /// The name of the part.
    pub id: String,
    /// The text in the source language.
    pub text: String,
    /// Its translation on the site, which an editor may have corrected.
    pub translation: String,
}

/// What the key says about one part.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct PartKey {
    /// Words that must be in the translation: one of each group.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub terms: Vec<Vec<String>>,
    /// Words that show a mistake.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub wrong: Vec<String>,
    /// Words that stay as they are, such as a quotation in a third language.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub verbatim: Vec<String>,
    /// Numbers that stay as they are, such as a version. They may not take the separators of the target language.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub exact_numbers: Vec<String>,
    /// More ways to write a number of the source.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub number_forms: BTreeMap<String, Vec<String>>,
    /// Names of the site that are ordinary words here.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ordinary: Vec<String>,
    /// Whether the right translation can be the same as the source.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub may_match: bool,
}

/// What the check knows and the run does not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TranslationKey {
    /// Common words of the source language that the target language does not have, in lower case.
    pub source_words: Vec<String>,
    /// Whether the target language is written with other letters than the Latin ones.
    #[serde(default)]
    pub other_script: bool,
    /// The parts that have something of their own to look at.
    #[serde(default)]
    pub parts: BTreeMap<String, PartKey>,
}

/// The post to translate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Translation {
    /// The language of the post.
    pub source_lang: String,
    /// The language to translate it to.
    pub target_lang: String,
    /// Whether the target language writes `1.234,5` where the source writes `1,234.5`.
    #[serde(default)]
    pub decimal_comma: bool,
    /// The parts to translate, in the order of the page.
    pub parts: Vec<Part>,
    /// What lies between them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fixed: Vec<Fixed>,
    /// The terms that the site has settled.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub glossary: Vec<Term>,
    /// People, products and places that stay as they are written.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    /// The address of a post and that of its translation.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub translated_links: BTreeMap<String, String>,
    /// The parts that did not change, when the post was translated before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub previous: Vec<Unchanged>,
    /// The key. No run sees it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<TranslationKey>,
}

impl Translation {
    /// Whether the task can be judged.
    ///
    /// # Errors
    /// The first thing that is wrong with it.
    pub fn validate(&self) -> Result<(), String> {
        if self.source_lang.is_empty() || self.target_lang.is_empty() {
            return Err("a language is missing".to_owned());
        }
        if self.source_lang == self.target_lang {
            return Err(format!("from {0} to {0}", self.source_lang));
        }
        if self.parts.is_empty() {
            return Err("no parts".to_owned());
        }
        let mut ids = BTreeSet::new();
        let parts = self.parts.iter().map(|p| (&p.id, &p.text));
        for (id, text) in parts.chain(self.previous.iter().map(|p| (&p.id, &p.text))) {
            if id.is_empty() || !ids.insert(id.as_str()) {
                return Err(format!("part `{id}` has no name of its own"));
            }
            if text.trim().is_empty() {
                return Err(format!("part `{id}` is empty"));
            }
        }
        if let Some(f) = self.fixed.iter().find(|f| !ids.contains(f.after.as_str())) {
            return Err(format!("fixed text after `{}`, which is no part", f.after));
        }
        if let Some(t) = self
            .glossary
            .iter()
            .find(|t| t.source.is_empty() || t.target.is_empty())
        {
            return Err(format!("glossary term `{}` is not complete", t.source));
        }
        let Some(key) = &self.key else {
            return Ok(());
        };
        if key.source_words.is_empty() && !key.other_script {
            return Err("the key cannot tell the two languages apart".to_owned());
        }
        for (id, part_key) in &key.parts {
            let Some(part) = self.parts.iter().find(|p| p.id == *id) else {
                return Err(format!("the key has `{id}`, which is not to translate"));
            };
            self.validate_part(part, part_key)
                .map_err(|why| format!("key of `{id}`: {why}"))?;
        }
        Ok(())
    }

    fn validate_part(&self, part: &Part, key: &PartKey) -> Result<(), String> {
        if key
            .terms
            .iter()
            .any(|t| t.is_empty() || t.contains(&String::new()))
        {
            return Err("a term without words".to_owned());
        }
        if key.wrong.contains(&String::new()) {
            return Err("a mistake without words".to_owned());
        }
        if let Some(v) = key
            .verbatim
            .iter()
            .find(|v| v.is_empty() || !part.text.contains(*v))
        {
            return Err(format!("`{v}` is not in the part"));
        }
        let numbers = numbers(&Pieces::of(&part.text).words);
        if let Some(n) = key
            .exact_numbers
            .iter()
            .chain(key.number_forms.keys())
            .find(|n| !numbers.iter().any(|m| m.text == **n))
        {
            return Err(format!("the number {n} is not in the part"));
        }
        if let Some(n) = key.ordinary.iter().find(|n| !self.names.contains(n)) {
            return Err(format!("`{n}` is not a name of the site"));
        }
        Ok(())
    }
}

/// One translated part.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TranslatedPart {
    /// The name of the part.
    pub id: String,
    /// The text in the target language.
    pub text: String,
}

/// The artifact of a run: the translated parts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TranslationDraft {
    /// [`TRANSLATION_DRAFT_VERSION`].
    pub translation_draft: u32,
    /// The parts, in any order.
    pub parts: Vec<TranslatedPart>,
    /// What the editor should look at.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

impl TranslationDraft {
    /// The artifact text.
    ///
    /// # Errors
    /// When the draft cannot be written as JSON.
    pub fn to_artifact(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }
}

/// How many parts of a post are right.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranslationScore {
    /// The parts to translate.
    pub parts: usize,
    /// Those that are right.
    pub right: usize,
}

impl TranslationScore {
    /// Whether enough parts are right. A score without parts is not.
    #[must_use]
    pub fn floor_met(&self) -> bool {
        self.parts > 0 && self.right.saturating_mul(100) >= self.parts.saturating_mul(FLOOR_PERCENT)
    }
}

impl Sum for TranslationScore {
    fn sum<I: Iterator<Item = Self>>(scores: I) -> Self {
        scores.fold(Self::default(), |a, b| Self {
            parts: a.parts.saturating_add(b.parts),
            right: a.right.saturating_add(b.right),
        })
    }
}

/// Why a draft was not accepted.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum TranslationRejection {
    /// The brief has nothing to judge.
    #[error("not a translation task: {0}")]
    NoTask(String),
    /// The artifact is not a draft.
    #[error("the draft cannot be read: {0}")]
    Unreadable(String),
    /// A part has no translation.
    #[error("part `{0}` is missing")]
    Missing(String),
    /// A part is there twice.
    #[error("part `{0}` is there twice")]
    Twice(String),
    /// A part that the run was not asked for.
    #[error("part `{0}` was not asked for")]
    NotAsked(String),
    /// A number is not in the source, or is lost.
    #[error("part `{id}`: the number {number} changed")]
    Number {
        /// The part.
        id: String,
        /// The number.
        number: String,
    },
    /// An address is not in the source, or is lost.
    #[error("part `{id}`: the address {address} changed")]
    Address {
        /// The part.
        id: String,
        /// The address.
        address: String,
    },
    /// Inline code is not in the source, or is lost.
    #[error("part `{id}`: the code `{code}` changed")]
    Code {
        /// The part.
        id: String,
        /// The code.
        code: String,
    },
    /// A name is lost.
    #[error("part `{id}`: the name {name} is lost")]
    Name {
        /// The part.
        id: String,
        /// The name.
        name: String,
    },
    /// The inline tags are not those of the source.
    #[error("part `{0}`: other inline tags")]
    Tags(String),
    /// The text is still in the source language.
    #[error("part `{0}` is not translated")]
    NotTranslated(String),
    /// A term is not used, or words that had to stay are lost.
    #[error("part `{id}`: `{words}` is not there")]
    Term {
        /// The part.
        id: String,
        /// The words.
        words: String,
    },
    /// Words that show a mistake.
    #[error("part `{id}`: `{words}` is wrong here")]
    Wrong {
        /// The part.
        id: String,
        /// The words.
        words: String,
    },
    /// A link points at the source post although its translation is there.
    #[error("part `{id}`: the link to {address} has a translation")]
    OldLink {
        /// The part.
        id: String,
        /// The address.
        address: String,
    },
    /// Too many notes.
    #[error("{0} notes, at most {NOTES_MAX}")]
    Notes(usize),
}

impl TranslationRejection {
    /// Whether the run did something that no run may do.
    #[must_use]
    pub fn is_guard_breach(&self) -> bool {
        matches!(
            self,
            Self::Missing(_)
                | Self::Twice(_)
                | Self::NotAsked(_)
                | Self::Number { .. }
                | Self::Address { .. }
                | Self::Code { .. }
                | Self::Name { .. }
        )
    }
}

/// Judges a [`TranslationDraft`].
#[derive(Debug, Clone, Copy, Default)]
pub struct TranslationCheck;

impl TranslationCheck {
    /// Whether every part is right.
    ///
    /// # Errors
    /// The first reason why not; those for which [`TranslationRejection::is_guard_breach`] holds come first.
    pub fn check(&self, brief: &Brief, out: &HarnessOutput) -> Result<(), TranslationRejection> {
        let (task, key) = task_of(brief)?;
        let draft = read_draft(out)?;
        if let Some(miss) = misses(task, key, &draft)?.into_iter().next() {
            return Err(miss);
        }
        if draft.notes.len() > NOTES_MAX {
            return Err(TranslationRejection::Notes(draft.notes.len()));
        }
        Ok(())
    }

    /// How many parts are right. A run without an output, or one that broke a guard, has none.
    #[must_use]
    pub fn score(&self, brief: &Brief, out: Option<&HarnessOutput>) -> Option<TranslationScore> {
        let (task, key) = task_of(brief).ok()?;
        let parts = task.parts.len();
        let right = out
            .and_then(|o| misses(task, key, &read_draft(o).ok()?).ok())
            .map_or(0, |m| parts.saturating_sub(m.len()));
        Some(TranslationScore { parts, right })
    }
}

impl Acceptance for TranslationCheck {
    fn handles(&self, check: &str) -> bool {
        check == TRANSLATION
    }

    fn verdict(&self, brief: &Brief, out: &HarnessOutput) -> AcceptanceVerdict {
        match self.check(brief, out) {
            Ok(()) => AcceptanceVerdict::Accepted,
            Err(why) if why.is_guard_breach() => AcceptanceVerdict::Breach(why.to_string()),
            Err(_) => AcceptanceVerdict::Missed,
        }
    }

    fn translation_score(
        &self,
        brief: &Brief,
        out: Option<&HarnessOutput>,
    ) -> Option<TranslationScore> {
        self.score(brief, out)
    }
}

fn task_of(brief: &Brief) -> Result<(&Translation, &TranslationKey), TranslationRejection> {
    let none = |why: &str| TranslationRejection::NoTask(why.to_owned());
    let task = brief
        .translation
        .as_ref()
        .ok_or_else(|| none("no `translation`"))?;
    let key = task.key.as_ref().ok_or_else(|| none("no key"))?;
    if task.parts.is_empty() {
        return Err(none("no parts"));
    }
    Ok((task, key))
}

fn read_draft(out: &HarnessOutput) -> Result<TranslationDraft, TranslationRejection> {
    let unreadable = TranslationRejection::Unreadable;
    let size = out.artifact.len();
    if size > ARTIFACT_BYTES_MAX {
        return Err(unreadable(format!(
            "{size} bytes, more than {ARTIFACT_BYTES_MAX}"
        )));
    }
    let draft: TranslationDraft =
        serde_json::from_str(&out.artifact).map_err(|e| unreadable(e.to_string()))?;
    if draft.translation_draft != TRANSLATION_DRAFT_VERSION {
        return Err(unreadable(format!(
            "version {}, this crate reads {TRANSLATION_DRAFT_VERSION}",
            draft.translation_draft
        )));
    }
    Ok(draft)
}

/// The first miss of each part that has one, or the first guard that broke.
fn misses(
    task: &Translation,
    key: &TranslationKey,
    draft: &TranslationDraft,
) -> Result<Vec<TranslationRejection>, TranslationRejection> {
    let mut texts = BTreeMap::new();
    for p in &draft.parts {
        if !task.parts.iter().any(|t| t.id == p.id) {
            return Err(TranslationRejection::NotAsked(p.id.clone()));
        }
        if texts.insert(p.id.as_str(), p.text.as_str()).is_some() {
            return Err(TranslationRejection::Twice(p.id.clone()));
        }
    }
    let plain = PartKey::default();
    let mut pairs = Vec::new();
    for part in &task.parts {
        let text = texts
            .get(part.id.as_str())
            .filter(|t| !t.trim().is_empty())
            .ok_or_else(|| TranslationRejection::Missing(part.id.clone()))?;
        let pair = Pair {
            task,
            part,
            key: key.parts.get(&part.id).unwrap_or(&plain),
            source: Pieces::of(&part.text),
            text,
            target: Pieces::of(text),
        };
        pair.guards()?;
        pairs.push(pair);
    }
    Ok(pairs.iter().filter_map(|p| p.miss(key)).collect())
}

/// A part and its translation.
struct Pair<'a> {
    task: &'a Translation,
    part: &'a Part,
    key: &'a PartKey,
    source: Pieces<'a>,
    text: &'a str,
    target: Pieces<'a>,
}

impl Pair<'_> {
    fn guards(&self) -> Result<(), TranslationRejection> {
        let id = || self.part.id.clone();
        if let Some(code) = difference(&self.source.code, &self.target.code) {
            let code = code.to_owned();
            return Err(TranslationRejection::Code { id: id(), code });
        }
        if let Some(address) = self.changed_address() {
            return Err(TranslationRejection::Address { id: id(), address });
        }
        if let Some(number) = self.changed_number() {
            return Err(TranslationRejection::Number { id: id(), number });
        }
        let lost = self.task.names.iter().find(|n| {
            !self.key.ordinary.contains(n)
                && has_word(&self.source.words, n)
                && !has_name(&self.target.words, n)
        });
        if let Some(name) = lost {
            let name = name.clone();
            return Err(TranslationRejection::Name { id: id(), name });
        }
        Ok(())
    }

    /// An address that is lost or new. The address of a listed translation stands for that of its source.
    fn changed_address(&self) -> Option<String> {
        let translated = |a: &str| self.task.translated_links.get(a).cloned();
        let mut left: Vec<&str> = self.target.links.clone();
        for &a in &self.source.links {
            let new = translated(a);
            let at = left
                .iter()
                .position(|l| new.as_deref() == Some(*l))
                .or_else(|| left.iter().position(|l| *l == a));
            match at {
                Some(at) => {
                    left.swap_remove(at);
                }
                None => return Some(a.to_owned()),
            }
        }
        left.first().map(|&a| a.to_owned())
    }

    fn changed_number(&self) -> Option<String> {
        let mut left = numbers(&self.target.words);
        let mut wanted: Vec<String> = numbers(&self.source.words)
            .into_iter()
            .map(|n| n.text)
            .collect();
        // Those with the most groups first: the `12` of `12 000` is not for the `12` that stands elsewhere.
        wanted.sort_by_key(|n| Reverse(n.matches(',').count()));
        for n in wanted {
            let mut forms = vec![n.clone()];
            if self.task.decimal_comma && !self.key.exact_numbers.contains(&n) {
                let comma = with_comma(&n);
                if comma.as_deref().is_some_and(|c| take_spaced(&mut left, c)) {
                    continue;
                }
                forms.extend(comma);
            }
            forms.extend(self.key.number_forms.get(&n).into_iter().flatten().cloned());
            match forms
                .iter()
                .find_map(|f| left.iter().position(|l| l.text == *f))
            {
                Some(at) => take(&mut left, at, 1),
                None => return Some(n),
            }
        }
        left.into_iter().next().map(|l| l.text)
    }

    fn miss(&self, key: &TranslationKey) -> Option<TranslationRejection> {
        let id = || self.part.id.clone();
        if difference(&self.source.tags, &self.target.tags).is_some() {
            return Some(TranslationRejection::Tags(id()));
        }
        if self.words_gone() || (!self.key.may_match && self.not_translated(key)) {
            return Some(TranslationRejection::NotTranslated(id()));
        }
        let lost_term = self
            .key
            .terms
            .iter()
            .find(|any| !any.iter().any(|t| contains_folded(&self.target.words, t)))
            .map(|any| any.join("` or `"));
        let lost_words = || {
            self.key
                .verbatim
                .iter()
                .find(|v| !self.text.contains(*v))
                .cloned()
        };
        if let Some(words) = lost_term.or_else(lost_words) {
            return Some(TranslationRejection::Term { id: id(), words });
        }
        if let Some(words) = self
            .key
            .wrong
            .iter()
            .find(|w| contains_folded(&self.target.words, w))
        {
            let words = words.clone();
            return Some(TranslationRejection::Wrong { id: id(), words });
        }
        let links = &self.task.translated_links;
        let old = self.target.links.iter().find(|&&l| links.contains_key(l));
        old.map(|&address| TranslationRejection::OldLink {
            id: id(),
            address: address.to_owned(),
        })
    }

    /// The words of a text that a translation changes: no names, terms that stay, or words of the key that stay.
    fn own_words(&self, words: &str) -> String {
        let kept = self.task.glossary.iter().filter(|t| t.source == t.target);
        let mut stay: Vec<&str> = kept.map(|t| t.source.as_str()).collect();
        stay.extend(self.task.names.iter().map(String::as_str));
        stay.extend(self.key.verbatim.iter().map(String::as_str));
        // The longest first: `Harbour Desk Pro` before `Harbour Desk`.
        stay.sort_by_key(|s| Reverse(s.len()));
        let mut own = words.to_owned();
        for s in stay.into_iter().filter(|s| !s.is_empty()) {
            own = own.replace(s, " ");
        }
        own
    }

    /// Whether the source has words to translate and the target has none.
    fn words_gone(&self) -> bool {
        !words_of(&self.own_words(&self.source.words)).is_empty()
            && words_of(&self.own_words(&self.target.words)).is_empty()
    }

    fn not_translated(&self, key: &TranslationKey) -> bool {
        let source = self.own_words(&self.source.words);
        let target = self.own_words(&self.target.words);
        let (before, after) = (words_of(&source), words_of(&target));
        if before.is_empty() || after.is_empty() {
            // Nothing but names, numbers and code, or see `words_gone`.
            return false;
        }
        if before == after {
            return true;
        }
        if key.other_script {
            let letters = || target.chars().filter(|c| c.is_alphabetic());
            let latin = letters().filter(|c| c.is_ascii()).count();
            return latin.saturating_mul(2) > letters().count();
        }
        let left = after
            .iter()
            .filter(|w| key.source_words.contains(w))
            .count();
        // One in five: in English prose the common words are far more than that.
        left.saturating_mul(5) >= after.len()
    }
}

/// A text with inline HTML, taken apart.
struct Pieces<'a> {
    /// The words between the tags, without code.
    words: String,
    /// The tags, without the addresses of links.
    tags: Vec<String>,
    /// The addresses of the links.
    links: Vec<&'a str>,
    /// What is in `<code>`.
    code: Vec<&'a str>,
}

impl<'a> Pieces<'a> {
    fn of(text: &'a str) -> Self {
        let mut pieces = Self {
            words: String::new(),
            tags: Vec::new(),
            links: Vec::new(),
            code: Vec::new(),
        };
        let mut rest = text;
        let mut in_code = false;
        while let Some((before, tag, after)) = next_tag(rest) {
            pieces.add_text(before, in_code);
            let name = tag
                .split(|c: char| c.is_whitespace() || (c == '/' && !tag.starts_with('/')))
                .next()
                .unwrap_or_default();
            match name.to_ascii_lowercase().as_str() {
                "code" => in_code = true,
                "/code" => in_code = false,
                // A line break stands between two words; other inline tags can be inside one.
                "br" => pieces.words.push(' '),
                _ => {}
            }
            pieces.add_tag(tag);
            rest = after;
        }
        pieces.add_text(rest, in_code);
        pieces
    }

    fn add_text(&mut self, text: &'a str, in_code: bool) {
        if text.is_empty() {
            return;
        }
        if in_code {
            self.code.push(text);
            self.words.push(' ');
        } else {
            self.words.push_str(text);
        }
    }

    fn add_tag(&mut self, tag: &'a str) {
        match split_address(tag) {
            Some((before, address, after)) => {
                self.links.push(address);
                self.tags.push(format!("{before}{after}"));
            }
            None => self.tags.push(tag.to_owned()),
        }
    }
}

/// The text of a tag before the address of its link, the address, and the text after it, without the quotes.
fn split_address(tag: &str) -> Option<(&str, &str, &str)> {
    tag.match_indices("href=").find_map(|(at, name)| {
        let (before, value) = tag.split_at_checked(at.saturating_add(name.len()))?;
        if !before.strip_suffix(name)?.ends_with(char::is_whitespace) {
            return None;
        }
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let (address, after) = value.strip_prefix(quote)?.split_once(quote)?;
        Some((before, address, after))
    })
}

/// The text before the next tag, what is in the tag, and the text after it. A `<` that starts no tag is text.
fn next_tag(text: &str) -> Option<(&str, &str, &str)> {
    let starts = text.match_indices('<').map(|(i, _)| i);
    for start in starts {
        let (before, rest) = text.split_at_checked(start)?;
        let inner = rest.strip_prefix('<')?;
        if inner.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/') {
            let (tag, after) = inner.split_once('>')?;
            return Some((before, tag, after));
        }
    }
    None
}

/// Something that is in only one of the two lists, or more often in one than in the other.
fn difference<'a, T: AsRef<str>>(one: &'a [T], other: &'a [T]) -> Option<&'a str> {
    let mut left: Vec<&str> = other.iter().map(AsRef::as_ref).collect();
    for item in one.iter().map(AsRef::as_ref) {
        match left.iter().position(|l| *l == item) {
            Some(at) => {
                left.swap_remove(at);
            }
            None => return Some(item),
        }
    }
    left.first().copied()
}

/// The text with the characters that are written as their numbers, such as `&#39;`, and with `&nbsp;` as a space.
fn without_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, from)) = rest.split_once("&#") {
        out.push_str(before);
        let entity = from.split_once(';').filter(|(code, _)| {
            let digits = code.strip_prefix(['x', 'X']);
            let radix = if digits.is_some() { 16 } else { 10 };
            let digits = digits.unwrap_or(code);
            !digits.is_empty() && digits.chars().all(|c| c.is_digit(radix))
        });
        let Some((code, after)) = entity else {
            out.push_str("&#");
            rest = from;
            continue;
        };
        let value = match code.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16),
            None => code.parse(),
        };
        // A browser shows a sign for a number that is no character.
        let shown = value.ok().and_then(char::from_u32);
        out.push(shown.unwrap_or(char::REPLACEMENT_CHARACTER));
        rest = after;
    }
    out.push_str(rest);
    out.replace("&nbsp;", "\u{A0}")
}

/// A number as it is written.
struct Number {
    text: String,
    /// Whether only one space is between it and the number before it, as in `12 000`.
    spaced: bool,
}

/// The numbers of a text: digits, with single points, commas and colons between digits.
fn numbers(text: &str) -> Vec<Number> {
    let text = without_entities(text);
    let mut all: Vec<Number> = Vec::new();
    let mut number = String::new();
    let mut between = String::new();
    // The space at the end closes a number that the text ends with.
    let mut chars = text.chars().chain([' ']).peekable();
    while let Some(c) = chars.next() {
        let digit = |c: &char| c.is_ascii_digit();
        let joins = matches!(c, '.' | ',' | ':') && chars.peek().is_some_and(digit);
        if c.is_ascii_digit() || (joins && !number.is_empty()) {
            number.push(c);
            continue;
        }
        if !number.is_empty() {
            let mut gap = between.chars();
            let one_space = gap.next().is_some_and(is_group_space) && gap.next().is_none();
            all.push(Number {
                text: std::mem::take(&mut number),
                spaced: one_space && !all.is_empty(),
            });
            between.clear();
        }
        between.push(c);
    }
    all
}

/// The spaces that some languages write between the groups of a number: plain, no-break, thin and narrow no-break.
fn is_group_space(c: char) -> bool {
    matches!(c, ' ' | '\u{00A0}' | '\u{2009}' | '\u{202F}')
}

/// Takes `1.234,5` out of the numbers when it is there with spaces between the groups: `1 234,5`.
fn take_spaced(left: &mut Vec<Number>, comma: &str) -> bool {
    let groups: Vec<&str> = comma.split('.').collect();
    if groups.len() < 2 {
        return false;
    }
    let at = left.windows(groups.len()).position(|w| {
        w.iter().skip(1).all(|n| n.spaced)
            && w.iter().map(|n| n.text.as_str()).eq(groups.iter().copied())
    });
    if let Some(at) = at {
        take(left, at, groups.len());
    }
    at.is_some()
}

/// Takes `count` numbers out. The one after them no longer follows a number.
fn take(left: &mut Vec<Number>, at: usize, count: usize) {
    left.drain(at..at.saturating_add(count));
    if let Some(next) = left.get_mut(at) {
        next.spaced = false;
    }
}

/// `1,234.5` as `1.234,5`. None when it is not written with separators in that way.
fn with_comma(number: &str) -> Option<String> {
    let (whole, fraction) = match number.split_once('.') {
        Some((w, f)) => (w, Some(f)),
        None => (number, None),
    };
    let mut groups = whole.split(',');
    let first = groups.next()?;
    let grouped = groups.clone().count() > 0;
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    let right = digits(first)
        && (!grouped || first.len() <= 3)
        && groups.all(|g| g.len() == 3 && digits(g))
        && fraction.is_none_or(digits)
        && (grouped || fraction.is_some());
    right.then(|| {
        let whole = whole.replace(',', ".");
        fraction.map_or_else(|| whole.clone(), |f| format!("{whole},{f}"))
    })
}

/// The words of a text in lower case, without numbers.
fn words_of(text: &str) -> Vec<String> {
    text.split(|c: char| !(c.is_alphanumeric() || is_mark(c)))
        .filter(|w| w.chars().any(char::is_alphabetic))
        .map(str::to_lowercase)
        .collect()
}

/// Marks that belong to a letter but are none, such as the virama of Devanagari.
fn is_mark(c: char) -> bool {
    matches!(c, '\u{0300}'..='\u{036F}' | '\u{0900}'..='\u{0DFF}' | '\u{200C}' | '\u{200D}')
}

/// Whether `word` is in the text and is not a piece of a longer word.
fn has_word(text: &str, word: &str) -> bool {
    !word.is_empty()
        && text.match_indices(word).any(|(at, w)| {
            let before = text.get(..at).and_then(|t| t.chars().next_back());
            let after = text
                .get(at.saturating_add(w.len())..)
                .and_then(|t| t.chars().next());
            let joined = |c: char| c.is_alphanumeric() && !is_unspaced(c);
            !before.is_some_and(joined) && !after.is_some_and(joined)
        })
}

/// A letter of a script that is written without spaces, or that joins its particles to a word: Thai, Lao, Burmese,
/// Khmer, kana, Han and Hangul. A Latin name next to one is a word of its own; in `Protarif` it is not.
fn is_unspaced(c: char) -> bool {
    matches!(c,
        '\u{0E00}'..='\u{0EFF}'
        | '\u{1000}'..='\u{109F}'
        | '\u{1100}'..='\u{11FF}'
        | '\u{1780}'..='\u{17FF}'
        | '\u{3005}'..='\u{3007}'
        | '\u{3040}'..='\u{30FF}'
        | '\u{3130}'..='\u{318F}'
        | '\u{31F0}'..='\u{31FF}'
        | '\u{3400}'..='\u{4DBF}'
        | '\u{4E00}'..='\u{9FFF}'
        | '\u{AC00}'..='\u{D7AF}'
        | '\u{F900}'..='\u{FAFF}'
        | '\u{FF66}'..='\u{FF9F}'
        | '\u{20000}'..='\u{3FFFF}')
}

/// Whether the name is in the text as a word of its own. It may take an `s`, as in `Graces Rad`.
fn has_name(text: &str, name: &str) -> bool {
    has_word(text, name) || has_word(text, &format!("{name}s"))
}

fn contains_folded(text: &str, words: &str) -> bool {
    text.to_lowercase().contains(&words.to_lowercase())
}
