// SPDX-License-Identifier: Apache-2.0
//! Checks and texts that are the same in every binding.

use sarathi::protocol::{Event, Outcome};
use sarathi::tools::Mode;
use serde_json::Value;

/// An answer's token limit unless the caller gives one.
pub const MAX_TOKENS: u32 = 8192;

/// How much of an unexpected error the model reads, in characters.
const MAX_ERROR: usize = 2000;

/// The permission mode called `name`.
///
/// # Errors
/// What is wrong with the name.
pub fn mode(name: &str) -> Result<Mode, String> {
    Ok(match name {
        "default" => Mode::Default,
        "accept_edits" => Mode::AcceptEdits,
        "plan" => Mode::Plan,
        "bypass" => Mode::Bypass,
        other => {
            return Err(format!(
                "mode {other:?} is not one of default, accept_edits, plan, bypass"
            ));
        }
    })
}

/// Checks that `name` can be a tool's name.
///
/// # Errors
/// What is wrong with it.
pub fn tool_name(name: &str) -> Result<(), String> {
    let allowed = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    if name.is_empty() || name.len() > 64 || !name.chars().all(allowed) {
        return Err(format!(
            "`{name}` cannot be a tool's name: use 1 to 64 letters, digits, `_` or `-`"
        ));
    }
    Ok(())
}

/// Checks that the `subject` of the tool `name` is a field of its input.
///
/// A schema without `properties` can name its fields in other ways (`$ref`, `allOf`), so any subject passes there.
///
/// # Errors
/// That it is not one.
pub fn subject(name: &str, subject: &str, schema: &Value) -> Result<(), String> {
    match schema.get("properties") {
        Some(Value::Object(fields)) if !fields.contains_key(subject) => Err(format!(
            "tool `{name}`: the subject `{subject}` is not one of its parameters"
        )),
        _ => Ok(()),
    }
}

/// Checks that no two tools have the same name.
///
/// # Errors
/// Which name is there twice.
pub fn distinct(names: &[&str]) -> Result<(), String> {
    for (at, name) in names.iter().enumerate() {
        if names[..at].contains(name) {
            return Err(format!("two tools are named `{name}`"));
        }
    }
    Ok(())
}

/// An unexpected error's text, as much of it as the model reads.
#[must_use]
pub fn cut(mut text: String) -> String {
    if let Some((end, _)) = text.char_indices().nth(MAX_ERROR) {
        text.truncate(end);
        text.push_str("...");
    }
    text
}

/// The name of `outcome`, as in a `done` event.
#[must_use]
pub fn outcome_name(outcome: Outcome) -> String {
    match serde_json::to_value(outcome) {
        Ok(serde_json::Value::String(name)) => name,
        _ => "unknown".to_owned(),
    }
}

/// Reads a turn that is only asked for its reply: give it each event, then the end.
#[derive(Debug, Default)]
pub struct Reply {
    detail: Option<Box<str>>,
}

/// A turn that did not finish.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the turn ended as {outcome}{}", detail.as_ref().map(|d| format!(": {d}")).unwrap_or_default())]
pub struct NotFinished {
    /// The outcome's name.
    pub outcome: String,
    detail: Option<Box<str>>,
}

impl Reply {
    /// Notes the last error the turn reported.
    pub fn event(&mut self, event: Event) {
        if let Event::Error { detail, .. } = event {
            self.detail = Some(detail);
        }
    }

    /// The reply of the turn that ended as `outcome`; empty if the model said nothing.
    ///
    /// # Errors
    /// [`NotFinished`] unless the outcome is `finished`.
    pub fn end(self, outcome: Outcome, reply: Option<Box<str>>) -> Result<String, NotFinished> {
        if outcome == Outcome::Finished {
            return Ok(reply.map(String::from).unwrap_or_default());
        }
        Err(NotFinished {
            outcome: outcome_name(outcome),
            detail: self.detail,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sarathi::protocol::ErrorKind;
    use serde_json::json;

    #[test]
    fn names_are_checked() {
        for good in ["a", "row_count", "A-1", &"x".repeat(64)] {
            assert_eq!(tool_name(good), Ok(()));
        }
        for bad in ["", "a b", "é", "a.b", &"x".repeat(65)] {
            assert!(tool_name(bad).unwrap_err().contains("1 to 64 letters"));
        }
        assert_eq!(distinct(&["a", "b"]), Ok(()));
        assert_eq!(
            distinct(&["a", "b", "a"]).unwrap_err(),
            "two tools are named `a`"
        );
    }

    #[test]
    fn a_subject_is_a_field_of_the_input() {
        let schema = json!({"type": "object", "properties": {"path": {}}});
        assert_eq!(subject("t", "path", &schema), Ok(()));
        assert_eq!(
            subject("t", "file", &schema).unwrap_err(),
            "tool `t`: the subject `file` is not one of its parameters"
        );
        assert!(subject("t", "file", &json!({"properties": {}})).is_err());
        for open in [json!({"$ref": "#/$defs/a"}), json!({"type": "object"})] {
            assert_eq!(subject("t", "file", &open), Ok(()));
        }
    }

    #[test]
    fn modes_have_names() {
        assert_eq!(mode("plan"), Ok(Mode::Plan));
        assert_eq!(
            mode("Plan").unwrap_err(),
            "mode \"Plan\" is not one of default, accept_edits, plan, bypass"
        );
    }

    #[test]
    fn a_long_error_is_cut_at_a_character() {
        assert_eq!(cut("é".repeat(2000)), "é".repeat(2000));
        assert_eq!(cut("é".repeat(2001)), "é".repeat(2000) + "...");
    }

    #[test]
    fn a_turn_that_did_not_finish_says_why() {
        let done = Reply::default().end(Outcome::Finished, Some("hi".into()));
        assert_eq!(done.unwrap(), "hi");
        assert_eq!(Reply::default().end(Outcome::Finished, None).unwrap(), "");
        let mut reply = Reply::default();
        for detail in ["first", "last"] {
            reply.event(Event::Error {
                kind: ErrorKind::Upstream,
                detail: detail.into(),
            });
        }
        let error = reply.end(Outcome::Failed, None).unwrap_err();
        assert_eq!(error.outcome, "failed");
        assert_eq!(error.to_string(), "the turn ended as failed: last");
        let error = Reply::default().end(Outcome::RanOut, None);
        assert_eq!(error.unwrap_err().to_string(), "the turn ended as ran_out");
    }
}
