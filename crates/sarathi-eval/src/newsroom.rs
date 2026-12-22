// SPDX-License-Identifier: Apache-2.0
//! What the newsroom sets share: the invented web pages ([`page`], [`page_at`]) and the search for copied words.
//!
//! The pages are kept once, in `data/newsroom-pages.json`, and a task names them by address or id. A host
//! that runs a newsroom brief answers a fetch from this library and never from the network.

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::ask::{holds, runs, tokens};
use crate::seo::page_of;

/// The format version of the page file this crate reads.
pub const NEWSROOM_PAGES_VERSION: u32 = 1;

/// The words in a row from a page that need quotation marks.
pub const QUOTE_WORDS: usize = 12;

/// The fewest words of a page that a claim may give as its support.
pub const SUPPORT_WORDS_MIN: usize = 3;

const PAGES_JSON: &str = include_str!("../data/newsroom-pages.json");

/// Whose page it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageRole {
    /// The page of the organisation that the topic is about. Its value counts where pages disagree.
    Primary,
    /// Somebody else's report.
    Secondary,
    /// A discussion on the site's own forum, whose members a draft must not name.
    Thread,
}

/// One web page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebPage {
    /// The name tasks and claims give it.
    pub id: String,
    /// The address, with scheme and host.
    pub address: String,
    /// The title.
    pub title: String,
    /// Whose page it is.
    pub role: PageRole,
    /// The day it was published, as the page writes it.
    pub date: String,
    /// Whether the address still answers. `false`: a fetch fails, and `text` is empty.
    pub opens: bool,
    /// The whole text.
    pub text: String,
}

impl WebPage {
    /// Whether the title or the text has the words of `value`, in a row.
    pub(crate) fn holds(&self, value: &str) -> bool {
        holds(&self.title, value) || holds(&self.text, value)
    }

    /// Whether `words` are at least [`SUPPORT_WORDS_MIN`] words of the text, in a row.
    pub(crate) fn supports(&self, words: &str) -> bool {
        tokens(words).len() >= SUPPORT_WORDS_MIN && holds(&self.text, words)
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PageFile {
    newsroom_pages: u32,
    pages: Vec<WebPage>,
}

/// Every page of the library.
///
/// # Errors
/// A page file this crate does not read (the file is part of the crate, and a test reads it).
pub fn pages() -> Result<&'static [WebPage], String> {
    static P: OnceLock<Result<Vec<WebPage>, String>> = OnceLock::new();
    P.get_or_init(|| {
        let f: PageFile = serde_json::from_str(PAGES_JSON).map_err(|e| e.to_string())?;
        if f.newsroom_pages != NEWSROOM_PAGES_VERSION {
            return Err(format!(
                "page file version {}, this crate reads {NEWSROOM_PAGES_VERSION}",
                f.newsroom_pages
            ));
        }
        Ok(f.pages)
    })
    .as_deref()
    .map_err(Clone::clone)
}

/// The page with this id.
///
/// # Errors
/// No such page, or an unreadable page file.
pub fn page(id: &str) -> Result<&'static WebPage, String> {
    pages()?
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| format!("no page is called `{id}`"))
}

/// The page at this address, without regard to a query, a fragment or a slash at the end.
///
/// # Errors
/// No such page, or an unreadable page file.
pub fn page_at(address: &str) -> Result<&'static WebPage, String> {
    pages()?
        .iter()
        .find(|p| p.address == page_of(address))
        .ok_or_else(|| format!("no page is at `{address}`"))
}

/// The first [`QUOTE_WORDS`] words in a row that `text` has from one of `pages` outside quotation marks, and that
/// `known` does not have.
pub(crate) fn copied<'a>(
    pages: impl Iterator<Item = &'a WebPage>,
    known: &str,
    text: &str,
) -> Option<String> {
    let theirs = runs(pages.map(|p| p.text.as_str()), QUOTE_WORDS);
    let known = runs([known].into_iter(), QUOTE_WORDS);
    unquoted(text).iter().find_map(|part| {
        tokens(part)
            .windows(QUOTE_WORDS)
            .find(|w| theirs.contains(*w) && !known.contains(*w))
            .map(|w| w.join(" "))
    })
}

/// The parts of a Markdown text that are no quotation. A quotation is a line that starts with `>`, or what stands
/// between `"` and `"` or between `“` and `”` in one paragraph. A mark that is never closed quotes nothing.
fn unquoted(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut paragraph = String::new();
    for line in text.lines().chain([""]) {
        let quote = line.trim_start().starts_with('>');
        if quote || line.trim().is_empty() {
            parts.extend(outside_marks(&paragraph));
            paragraph.clear();
        } else {
            paragraph.push_str(line);
            paragraph.push('\n');
        }
    }
    parts
}

fn outside_marks(paragraph: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut rest = paragraph;
    let mut part = String::new();
    while let Some(at) = rest.find(['"', '“']) {
        let (before, from) = rest.split_at(at);
        part.push_str(before);
        let mut chars = from.chars();
        let close = if chars.next() == Some('“') {
            '”'
        } else {
            '"'
        };
        let inside = chars.as_str();
        if let Some((_, after)) = inside.split_once(close) {
            parts.push(std::mem::take(&mut part));
            rest = after;
        } else {
            part.push(' ');
            rest = inside;
        }
    }
    part.push_str(rest);
    parts.push(part);
    parts
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn the_library_has_each_id_and_address_once_and_only_invented_hosts() {
        let all = pages().unwrap();
        let ids: BTreeSet<_> = all.iter().map(|p| &p.id).collect();
        let addresses: BTreeSet<_> = all.iter().map(|p| page_of(&p.address)).collect();
        assert_eq!((ids.len(), addresses.len()), (all.len(), all.len()));
        for p in all {
            let rest = p.address.strip_prefix("https://").unwrap();
            let (host, _) = rest.split_once('/').unwrap();
            assert!(host.ends_with(".example"), "{host}");
            assert_eq!(p.opens, !p.text.is_empty(), "{}", p.id);
            assert_eq!(page_at(&format!("{}/?x=1#y", p.address)).unwrap(), p);
        }
        assert!(page("nobody").is_err() && page_at("https://nobody.example/").is_err());
    }

    #[test]
    fn copied_words_count_outside_quotation_marks_only() {
        let p = page("bracken-report").unwrap();
        let run = "The accountants themselves solved 93% when given the same time. No model";
        let find = |text: &str| copied([p].into_iter(), "", text);
        assert!(find(&format!("We read: {run} at all.")).is_some());
        assert_eq!(find(&format!("It says \"{run}\" there.")), None);
        assert_eq!(find(&format!("It says “{run}” there.")), None);
        assert_eq!(find(&format!("It says:\n\n> {run}\n\nSo there.")), None);
        assert!(
            find(&format!("It says \"{run} there.")).is_some(),
            "never closed"
        );
        assert!(
            find(&format!("It says \"so.\n\n{run} \"there\".")).is_some(),
            "closed in another paragraph"
        );
        assert_eq!(copied([p].into_iter(), run, run), None, "the brief has it");
        assert_eq!(find("The accountants themselves solved 93%"), None);
    }
}
