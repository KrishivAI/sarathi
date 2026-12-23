// SPDX-License-Identifier: Apache-2.0
//! What a text written about a post may say: the numbers, names and addresses the check knows, and the readers that
//! find them in plain text. Shared by the checks of drafts that stand beside a post ([`crate::social`],
//! [`crate::aeo`]).

use std::collections::BTreeSet;

use serde_json::Value;

use crate::ask::links_of;
use crate::seo::page_of;
use crate::writing::{Content, number_words, numbers, sentences};

/// Words in capitals that are no name a post must have: common short forms, and words written large for weight.
const COMMON_CAPITALS: [&str; 24] = [
    "I", "A", "API", "CMS", "CSS", "CSV", "DR", "FAQ", "HTML", "ID", "IT", "JSON", "OK", "PDF",
    "PS", "RSS", "SEO", "TL", "UI", "URL", "NEW", "NO", "NOT", "ALL",
];

/// What a text may say: the numbers, words and addresses of a post and of the texts beside it.
pub(crate) struct Known {
    numbers: BTreeSet<String>,
    words: BTreeSet<String>,
    links: BTreeSet<String>,
}

/// What a text says and nothing it was written from does.
pub(crate) enum Invented {
    /// A number, in digits or in words.
    Number(String),
    /// A word that looks like a name.
    Name(String),
}

impl Known {
    /// What `blocks`, the post's `address` and the `others` (its title, the site's voice) say.
    pub(crate) fn of(blocks: &[Value], address: &str, others: &[&str]) -> Self {
        let content = Content::of(blocks);
        let others = others.iter().copied();
        let texts: Vec<&str> = content.passages().chain(others.clone()).collect();
        let links = texts
            .iter()
            .flat_map(|t| links_of(t))
            .chain(content.kept_values())
            .chain(content.blank_links.iter().map(String::as_str))
            .chain([address]);
        Self {
            numbers: content.numbers(others),
            words: texts
                .iter()
                .flat_map(|t| t.split_whitespace())
                .flat_map(pieces)
                .map(|p| singular(&p.to_lowercase()))
                .collect(),
            links: links.map(|l| page_of(l).to_owned()).collect(),
        }
    }

    pub(crate) fn has_name(&self, piece: &str) -> bool {
        COMMON_CAPITALS.contains(&piece) || self.words.contains(&singular(&piece.to_lowercase()))
    }

    /// The first number or name in `text`, its addresses and line counters left out, that is not known.
    pub(crate) fn invented(&self, text: &str) -> Option<Invented> {
        let text = without_counters(&without_links(text));
        // `one of them` and `two ways` are no claim about the post; a spelled number above ten is.
        let spelled = number_words(&text)
            .into_iter()
            .filter(|n| n.parse::<u64>().is_ok_and(|n| n > 10));
        let mut all = numbers(&text).into_iter().chain(spelled);
        if let Some(number) = all.find(|n| !self.numbers.contains(n)) {
            return Some(Invented::Number(number));
        }
        let mut names = names(&text).into_iter();
        names.find(|n| !self.has_name(n)).map(Invented::Name)
    }

    /// The first address in `text` that is not known.
    pub(crate) fn unknown_link<'a>(&self, text: &'a str) -> Option<&'a str> {
        let mut links = links_of(text).into_iter();
        links.find(|l| !self.links.contains(page_of(l)))
    }
}

/// `text` with every address taken out.
pub(crate) fn without_links(text: &str) -> String {
    let mut links = links_of(text);
    links.retain(|l| !l.is_empty());
    // The longest first: one address can be the start of another.
    links.sort_by_key(|l| std::cmp::Reverse(l.len()));
    links.iter().fold(text.to_owned(), |t, l| t.replace(l, " "))
}

/// `text` without what only counts its lines: `1.` and `2)` at the start of a line, and digits drawn as emoji.
fn without_counters(text: &str) -> String {
    let line = |l: &str| {
        let l = l.trim_start();
        let rest = l.trim_start_matches(|c: char| c.is_ascii_digit());
        let counter = l.len() - rest.len();
        let after = rest.strip_prefix(['.', ')']).filter(|r| r.starts_with(' '));
        let l = after.filter(|_| (1..=2).contains(&counter)).unwrap_or(l);
        let mut out = String::new();
        let mut chars = l.chars().peekable();
        while let Some(c) = chars.next() {
            let drawn = matches!(chars.peek(), Some('\u{fe0f}' | '\u{20e3}'));
            if !(c.is_ascii_digit() && drawn) {
                out.push(c);
            }
        }
        out
    };
    text.lines().map(line).collect::<Vec<_>>().join("\n")
}

/// The words of one token as they are written, cut at everything but letters, digits and apostrophes.
pub(crate) fn pieces(token: &str) -> impl Iterator<Item = &str> {
    token
        .split(|c: char| !(c.is_alphanumeric() || matches!(c, '\'' | '\u{2019}')))
        .map(|p| p.trim_matches(['\'', '\u{2019}']))
        .filter(|p| !p.is_empty())
}

/// A word without the ending of a plural or a possessive, so that `Tuesdays` and `Mira's` are `tuesday` and `mira`.
pub(crate) fn singular(word: &str) -> String {
    let w = word.replace('\u{2019}', "'");
    let w = w.strip_suffix("'s").unwrap_or(&w);
    w.strip_suffix('s').unwrap_or(w).to_owned()
}

/// The words of `text` that look like names: a capital first letter inside a sentence, or a capital further in.
fn names(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for s in sentences(text) {
        let tokens: Vec<&str> = s.split_whitespace().collect();
        let capital = |p: &str| p.starts_with(char::is_uppercase);
        let inner = |p: &str| p.chars().skip(1).any(char::is_uppercase);
        let long = |p: &&str| p.chars().filter(|c| c.is_alphabetic()).count() >= 4;
        let later: Vec<&str> = tokens
            .iter()
            .skip(1)
            .flat_map(|t| pieces(t))
            .filter(long)
            .collect();
        // `KEY POINTS` is a heading, not two names.
        if later.len() + 1 >= 2 && !s.chars().any(char::is_lowercase) {
            continue;
        }
        let capitals = later.iter().filter(|p| capital(p)).count();
        let title_case = capitals >= 3 && capitals * 2 > later.len();
        let mut starts = true;
        for t in tokens {
            let quoted = t.starts_with(['"', '\'', '\u{201c}', '\u{2018}', '(']);
            for p in pieces(t) {
                if inner(p) || (capital(p) && !starts && !quoted && !title_case) {
                    out.push(p.to_owned());
                }
                starts = false;
            }
            if t.ends_with(':') || !t.contains(char::is_alphanumeric) {
                starts = true;
            }
        }
    }
    out
}

/// The first Markdown or HTML mark in `text`.
pub(crate) fn markup(text: &str) -> Option<String> {
    let line = |l: &str| {
        let rest = l.trim_start().trim_start_matches('#');
        l.trim_start().starts_with('#') && rest.starts_with(' ')
    };
    if text.lines().any(line) {
        return Some("# ".to_owned());
    }
    if let Some(m) = ["**", "__", "](", "`"].iter().find(|m| text.contains(**m)) {
        return Some((*m).to_owned());
    }
    text.match_indices('<')
        .filter_map(|(at, _)| text.get(at + 1..)?.chars().next())
        .find(|c| c.is_ascii_alphabetic() || *c == '/')
        .map(|c| format!("<{c}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_capitals_inside_a_sentence() {
        let of = |s: &str| names(s).join(" ");
        assert_eq!(
            of("The team moved to Lisbon. Then GitHub went down."),
            "Lisbon GitHub"
        );
        assert_eq!(of("What changed: Backups run at night."), "");
        assert_eq!(of("\u{1f389} Backups run \u{2192} Restores work."), "");
        assert_eq!(of("She said \u{201c}Always test\u{201d} to Mira"), "Mira");
        assert_eq!(of("How To Restore A Backup With GitHub"), "GitHub");
        assert_eq!(of("KEY POINTS"), "");
    }

    #[test]
    fn counters_and_addresses_are_no_numbers() {
        let of = |s: &str| numbers(&without_counters(&without_links(s)));
        assert!(
            of("1. Open it\n2) Close it\n3\u{fe0f}\u{20e3} Done https://example.org/2026/12")
                .is_empty()
        );
        assert_eq!(of("Save 12 files").into_iter().collect::<Vec<_>>(), ["12"]);
    }

    #[test]
    fn markup_is_found_and_plain_signs_are_not() {
        for m in ["**now**", "## Now", "[a](b)", "`x`", "<b>x</b>"] {
            assert!(markup(m).is_some(), "{m}");
        }
        for t in ["5 * 3 < 20", "#1 choice", "snake_case"] {
            assert_eq!(markup(t), None, "{t}");
        }
    }
}
