// SPDX-License-Identifier: Apache-2.0
//! The YAML subset the two Markdown formats use: `key: value` with plain, quoted and block (`|`, `>`) scalars, lists,
//! and one level of string map. A deeper structure is kept as [`Value::Other`], so a field nobody reads never rejects
//! a file, while a field that is read rejects a shape it cannot hold.

use crate::LoadError;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Value {
    Scalar(String),
    List(Vec<String>),
    Map(Vec<(String, String)>),
    Other,
}

#[derive(Debug)]
pub(crate) struct Document<'a> {
    fields: Vec<(String, Value)>,
    pub(crate) body: &'a str,
}

impl Document<'_> {
    pub(crate) fn get(&self, key: &str) -> Option<&Value> {
        self.fields.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// A string field; absent and empty are the same.
    pub(crate) fn scalar(&self, field: &'static str) -> Result<Option<&str>, LoadError> {
        match self.get(field) {
            None => Ok(None),
            Some(Value::Scalar(s)) => Ok(Some(s.as_str()).filter(|s| !s.is_empty())),
            Some(_) => Err(LoadError::Field {
                field,
                reason: "must be a string",
            }),
        }
    }

    pub(crate) fn required(&self, field: &'static str) -> Result<&str, LoadError> {
        self.scalar(field)?.ok_or(LoadError::Field {
            field,
            reason: "is required",
        })
    }
}

/// A line of the block with its number in the file.
type Line<'a> = (usize, &'a str);

pub(crate) fn parse(text: &str) -> Result<Document<'_>, LoadError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.split_inclusive('\n');
    let first = lines.next().ok_or(LoadError::NoFrontmatter)?;
    if first.trim_end() != "---" {
        return Err(LoadError::NoFrontmatter);
    }
    let mut block: Vec<Line<'_>> = Vec::new();
    let mut offset = first.len();
    for (i, line) in lines.enumerate() {
        offset += line.len();
        if line.trim_end() == "---" {
            let body = text.get(offset..).unwrap_or_default();
            return Ok(Document {
                fields: fields(&block)?,
                body,
            });
        }
        block.push((i + 2, line.trim_end()));
    }
    Err(LoadError::NoFrontmatter)
}

fn bad(line: usize, reason: &'static str) -> LoadError {
    LoadError::Frontmatter { line, reason }
}

fn indented(line: &str) -> bool {
    line.starts_with([' ', '\t'])
}

fn is_item(line: &str) -> bool {
    line == "-" || line.starts_with("- ")
}

fn fields(block: &[Line<'_>]) -> Result<Vec<(String, Value)>, LoadError> {
    let mut out: Vec<(String, Value)> = Vec::new();
    let mut rest = block;
    while let Some((&(number, line), tail)) = rest.split_first() {
        rest = tail;
        if line.is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        if indented(line) || is_item(line) {
            return Err(bad(number, "expected `key: value`"));
        }
        let (key, after) = split_key(line).ok_or_else(|| bad(number, "expected `key: value`"))?;
        if out.iter().any(|(k, _)| k == key) {
            return Err(bad(number, "the key is given twice"));
        }
        // The lines that belong to this key: indented, blank, or (for a list) `-` or a comment at the margin.
        let listed = after.is_empty() || after.starts_with('#');
        let end = rest
            .iter()
            .position(|&(_, l)| {
                !(l.is_empty() || indented(l) || (listed && (is_item(l) || l.starts_with('#'))))
            })
            .unwrap_or(rest.len());
        let (under, tail) = rest.split_at(end);
        rest = tail;
        out.push((key.to_owned(), value(number, after, under)?));
    }
    Ok(out)
}

/// `key: rest` or `key:`; the colon that ends a key is followed by a space or the end of the line.
fn split_key(line: &str) -> Option<(&str, &str)> {
    let (key, after) = match line.split_once(": ") {
        Some(pair) => pair,
        None => (line.strip_suffix(':')?, ""),
    };
    (!key.is_empty()).then(|| (key.trim_end(), after.trim()))
}

fn value(number: usize, after: &str, under: &[Line<'_>]) -> Result<Value, LoadError> {
    if let Some(header) = after.strip_prefix(['|', '>']) {
        // `-` strips the final newline, `+` keeps it; either way the result is trimmed here.
        if !matches!(strip_comment(header).trim(), "" | "-" | "+") {
            return Err(bad(number, "unsupported block scalar header"));
        }
        return Ok(Value::Scalar(block_scalar(after.starts_with('>'), under)));
    }
    let content: Vec<Line<'_>> = under
        .iter()
        .copied()
        .filter(|(_, l)| !l.is_empty() && !l.trim_start().starts_with('#'))
        .collect();
    let after = if after.starts_with('#') { "" } else { after };
    if after.is_empty() {
        match content.first() {
            None => return Ok(Value::Scalar(String::new())),
            Some((_, first)) if is_item(first.trim_start()) => return list(&content),
            Some((_, first))
                if !opens_nested(first.trim_start()) && split_key(first.trim_start()).is_some() =>
            {
                return map(&content);
            }
            Some(_) => {}
        }
    }
    let joined = fold(after, &content);
    if let Some(inner) = joined.strip_prefix('[') {
        return flow_list(number, inner);
    }
    if joined.starts_with(['{', '&', '*', '!']) {
        return Ok(Value::Other);
    }
    Ok(Value::Scalar(scalar(number, &joined)?))
}

/// Whether an unquoted text starts a collection, an anchor, an alias or a tag.
fn opens_nested(text: &str) -> bool {
    text.starts_with(['[', '{', '&', '*', '!']) || is_item(text)
}

/// Whether a list member is not a string: a nested collection, or an unquoted `key: value` pair.
fn is_collection(item: &str) -> bool {
    opens_nested(item) || (split_key(item).is_some() && !item.starts_with(['"', '\'']))
}

/// The rest of a `[a, b]` list. A member that is not a string makes the whole value [`Value::Other`].
fn flow_list(number: usize, inner: &str) -> Result<Value, LoadError> {
    let inner = strip_comment(inner)
        .trim_end()
        .strip_suffix(']')
        .ok_or_else(|| bad(number, "the list is not closed"))?;
    let members = split_outside(inner, |c| c == ',')
        .ok_or_else(|| bad(number, "a quote or a parenthesis is not closed"))?;
    if members.iter().any(|m| is_collection(m)) {
        return Ok(Value::Other);
    }
    let items = members
        .into_iter()
        .map(|item| scalar(number, item))
        .collect::<Result<_, _>>()?;
    Ok(Value::List(items))
}

fn fold(first: &str, more: &[Line<'_>]) -> String {
    let mut out = first.to_owned();
    for (_, line) in more {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(line.trim_start());
    }
    out
}

fn block_scalar(folded: bool, under: &[Line<'_>]) -> String {
    let indent = under
        .iter()
        .filter(|(_, l)| !l.is_empty())
        .map(|(_, l)| l.len() - l.trim_start_matches(' ').len())
        .min()
        .unwrap_or(0);
    let mut out = String::new();
    let mut blank = true;
    for (i, (_, line)) in under.iter().enumerate() {
        let line = line.get(indent..).unwrap_or_default();
        if i > 0 {
            // Folding turns a single break between two text lines into a space.
            match (folded, blank, line.is_empty()) {
                (true, false, false) => out.push(' '),
                (true, false, true) => {}
                _ => out.push('\n'),
            }
        }
        out.push_str(line);
        blank = line.is_empty();
    }
    out.trim().to_owned()
}

fn list(content: &[Line<'_>]) -> Result<Value, LoadError> {
    let mut items = Vec::new();
    for &(number, line) in content {
        let Some(item) = line.trim_start().strip_prefix("- ") else {
            return Ok(Value::Other);
        };
        let item = item.trim();
        if is_collection(item) {
            return Ok(Value::Other);
        }
        items.push(scalar(number, item)?);
    }
    Ok(Value::List(items))
}

fn map(content: &[Line<'_>]) -> Result<Value, LoadError> {
    let depth = |l: &str| l.len() - l.trim_start().len();
    let first = content.first().map_or(0, |(_, l)| depth(l));
    let mut pairs = Vec::new();
    for &(number, line) in content {
        match split_key(line.trim_start()) {
            Some((k, v)) if depth(line) == first && !v.is_empty() && !opens_nested(v) => {
                pairs.push((k.to_owned(), scalar(number, v)?));
            }
            _ => return Ok(Value::Other),
        }
    }
    Ok(Value::Map(pairs))
}

/// The characters of `text`, each with whether it is inside (or opens) quotes and whether quotes are open after it.
/// A quote opens only where a value or an argument can start, so the apostrophe of `it's` is text. Inside double quotes
/// `\` escapes the next character; `''` inside single quotes is a quote character.
fn quoting(text: &str) -> impl Iterator<Item = (usize, char, bool, bool)> {
    let (mut quote, mut escaped, mut closed, mut previous) = (None, false, None, None::<char>);
    text.char_indices().map(move |(i, c)| {
        let before = quote.is_some();
        let reopens = closed.take() == Some(c);
        match quote {
            Some(_) if escaped => escaped = false,
            Some('"') if c == '\\' => escaped = true,
            Some(q) if c == q => {
                quote = None;
                closed = Some(c);
            }
            Some(_) => {}
            None if matches!(c, '"' | '\'')
                && (reopens
                    || previous.is_none_or(|p| p.is_whitespace() || "[{(,=:".contains(p))) =>
            {
                quote = Some(c);
            }
            None => {}
        }
        previous = Some(c);
        (i, c, before || quote.is_some(), quote.is_some())
    })
}

/// Drops a ` # comment` that is not inside quotes.
fn strip_comment(text: &str) -> &str {
    if text.starts_with('#') {
        return "";
    }
    let mut space = false;
    for (i, c, quoted, _) in quoting(text) {
        if c == '#' && space && !quoted {
            return text.get(..i).unwrap_or(text).trim_end();
        }
        space = c == ' ';
    }
    text
}

fn scalar(number: usize, text: &str) -> Result<String, LoadError> {
    let text = text.trim();
    let mut chars = text.chars();
    let quote = match chars.next() {
        Some(q @ ('"' | '\'')) => q,
        _ => {
            let plain = strip_comment(text).trim_end();
            let null = matches!(plain, "~" | "null" | "Null" | "NULL");
            return Ok(if null {
                String::new()
            } else {
                plain.to_owned()
            });
        }
    };
    let mut out = String::new();
    while let Some(c) = chars.next() {
        if c == quote {
            if quote == '\'' && chars.as_str().starts_with('\'') {
                chars.next();
                out.push('\'');
                continue;
            }
            let tail = chars.as_str().trim_start();
            return if tail.is_empty() || tail.starts_with('#') {
                Ok(out)
            } else {
                Err(bad(number, "text after the closing quote"))
            };
        }
        if quote == '"' && c == '\\' {
            out.push(match chars.next() {
                Some('n') => '\n',
                Some('t') => '\t',
                Some(e @ ('"' | '\\' | '/')) => e,
                _ => return Err(bad(number, "unsupported escape")),
            });
            continue;
        }
        out.push(c);
    }
    Err(bad(number, "the quote is not closed"))
}

/// Splits at `separator` characters that are outside parentheses and quotes, dropping empty pieces:
/// `Bash(git add *) Read` is two tools. `None` when a quote or a parenthesis is not closed: what follows it would be
/// merged into one entry, and a restriction would be lost without a word.
pub(crate) fn split_outside(text: &str, separator: impl Fn(char) -> bool) -> Option<Vec<&str>> {
    let mut out = Vec::new();
    let (mut depth, mut start, mut open) = (0usize, 0, false);
    for (i, c, quoted, after) in quoting(text) {
        open = after;
        match c {
            _ if quoted => {}
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 && separator(c) => {
                out.extend(text.get(start..i));
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    if open || depth > 0 {
        return None;
    }
    out.extend(text.get(start..));
    out.retain(|piece| !piece.trim().is_empty());
    Some(out.into_iter().map(str::trim).collect())
}

/// The body without the blank lines around it; the indentation of its first line is Markdown and stays.
pub(crate) fn trim_blank_lines(mut body: &str) -> &str {
    while let Some((line, rest)) = body.split_once('\n') {
        if !line.trim().is_empty() {
            break;
        }
        body = rest;
    }
    body.trim_end()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(block: &str) -> Value {
        let text = format!("---\nk: {block}\n---\n");
        let doc = parse(&text).unwrap();
        match doc.get("k").unwrap() {
            Value::Scalar(s) => Value::Scalar(s.clone()),
            Value::List(l) => Value::List(l.clone()),
            Value::Map(m) => Value::Map(m.clone()),
            Value::Other => Value::Other,
        }
    }

    fn s(text: &str) -> Value {
        Value::Scalar(text.into())
    }

    #[test]
    fn a_comment_at_the_margin_does_not_end_a_list() {
        let list = Value::List(vec!["Read".into(), "Write".into()]);
        for block in [
            "\n  - Read\n# note\n  - Write",
            "\n- Read\n# note\n- Write",
            "# note\n- Read\n- Write",
        ] {
            assert_eq!(one(block), list, "{block}");
        }
        assert_eq!(one("|\n  a\n# note"), s("a"));
    }

    #[test]
    fn scalars_of_every_style() {
        assert_eq!(
            one("plain: with a colon # and a comment"),
            s("plain: with a colon")
        );
        assert_eq!(one(r#""a \"q\" # kept\n""#), s("a \"q\" # kept\n"));
        assert_eq!(one("'it''s'"), s("it's"));
        assert_eq!(one("~"), s(""));
        assert_eq!(one("first\n  second"), s("first second"));
        assert_eq!(one(">\n  a\n  b\n\n  c"), s("a b\nc"));
        assert_eq!(one("|-\n  a\n    b"), s("a\n  b"));
        assert_eq!(one("\n  on the next line"), s("on the next line"));
    }

    #[test]
    fn lists_maps_and_other_shapes() {
        let list = Value::List(vec!["a".into(), "b c".into()]);
        assert_eq!(one("[a, \"b c\"]"), list);
        assert_eq!(one("\n  - a\n  - b c"), list);
        assert_eq!(one("\n- a\n- b c"), list);
        assert_eq!(
            one("\n  v: \"1.0\"\n  author: me"),
            Value::Map(vec![
                ("v".into(), "1.0".into()),
                ("author".into(), "me".into())
            ])
        );
        assert_eq!(one("\n  PreToolUse:\n    - matcher: x"), Value::Other);
        assert_eq!(one("\n  - matcher: x\n    run: y"), Value::Other);
        assert_eq!(one("{a: 1}"), Value::Other);
    }

    #[test]
    fn the_body_follows_the_closing_line() {
        let doc = parse("\u{feff}---\r\nname: a\r\n# c\r\n---\r\n\r\n# Title\r\n---\r\n").unwrap();
        assert_eq!(doc.scalar("name").unwrap(), Some("a"));
        assert_eq!(doc.body, "\r\n# Title\r\n---\r\n");
    }

    #[test]
    fn what_is_not_read_is_refused_with_its_line() {
        for text in ["", "name: a\n", "---\nname: a\n"] {
            assert!(
                matches!(parse(text), Err(LoadError::NoFrontmatter)),
                "{text:?}"
            );
        }
        for (text, at) in [
            ("---\nnot a pair\n---\n", 2),
            ("---\n  indented: x\n---\n", 2),
            ("---\na: 1\na: 2\n---\n", 3),
            ("---\na: \"open\n---\n", 2),
            ("---\na: \"x\" y\n---\n", 2),
            ("---\na: \"\\q\"\n---\n", 2),
            ("---\na: [x\n---\n", 2),
            ("---\na: [\"x, y]\n---\n", 2),
            ("---\na: >2\n  x\n---\n", 2),
        ] {
            let got = parse(text).map(|_| ());
            assert!(
                matches!(got, Err(LoadError::Frontmatter { line, .. }) if line == at),
                "{text:?}: {got:?}"
            );
        }
    }

    #[test]
    fn splitting_respects_parentheses_and_quotes() {
        let spaced = |t| split_outside(t, char::is_whitespace).unwrap();
        let comma = |t| split_outside(t, |c| c == ',');
        assert_eq!(
            spaced("Bash(git add *)  Read \"a b\""),
            ["Bash(git add *)", "Read", "\"a b\""]
        );
        assert_eq!(
            comma("Agent(a, b), Read,").unwrap(),
            ["Agent(a, b)", "Read"]
        );
        assert_eq!(
            comma("Bash(don't), Write").unwrap(),
            ["Bash(don't)", "Write"]
        );
        for open in ["Bash(echo 'x), Write", "\"Read, Write", "Bash(x, Write"] {
            assert_eq!(comma(open), None, "{open}");
        }
    }

    #[test]
    fn comments_and_escapes_inside_quotes_are_text() {
        let list = |items: &[&str]| Value::List(items.iter().map(|&i| i.into()).collect());
        assert_eq!(
            one("[\"Bash(echo # tag)\", Read] # note"),
            list(&["Bash(echo # tag)", "Read"])
        );
        assert_eq!(
            one(r#"["Bash(echo \"a,b\")", 'it''s, # so']"#),
            list(&[r#"Bash(echo "a,b")"#, "it's, # so"])
        );
        assert_eq!(one("it's a test # note"), s("it's a test"));
        assert_eq!(one("\n  [Bash]"), list(&["Bash"]));
        assert_eq!(one("[\"[Bash]\"]"), list(&["[Bash]"]));
        assert_eq!(
            one("[\"Bash: x\", Bash(a:*)]"),
            list(&["Bash: x", "Bash(a:*)"])
        );
    }

    #[test]
    fn a_nested_collection_is_not_a_string() {
        for block in [
            "[[Bash]]",
            "[{a: 1}]",
            "[Bash: denied]",
            "[Read, Bash:]",
            "\n  - [Bash]",
            "\n  - - Bash",
            "\n  version: [1]",
            "\n  {a: 1}",
        ] {
            assert_eq!(one(block), Value::Other, "{block:?}");
        }
    }
}
