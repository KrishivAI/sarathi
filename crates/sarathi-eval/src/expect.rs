// SPDX-License-Identifier: Apache-2.0
//! A brief's own rules ([`Expect`], brief set version 4): what the result must hold for the brief to count as done,
//! checked by the structural check after its general rules. A rule reads only what the host reports in its
//! [`Proposal`]: a token value, the order of the sections (brief set version 6: or the exact list), the contrast of a named
//! pair, or (brief set version 5) the kind of no-change answer the run declared.

use serde::{Deserialize, Serialize};
use serde_json::{Number, Value};

use crate::structural::{NoChangeKind, Proposal};

/// One rule of a brief. Exactly one of `token`, `sections_in_order`, `sections_exactly`, `contrast` and
/// `no_change_kind` is set, with the
/// fields that shape takes:
/// - `token` (a JSON pointer into the proposal's `tokens`, such as `/colors/primary/light`) with at least one of
///   `equals`, `one_of`, `none_of`, `at_least` and `at_most`;
/// - `sections_in_order` (section kinds, at least one) and optionally `adjacent`;
/// - `sections_exactly` (section kinds, at least one) and optionally `ignoring`: the result's sections, less the
///   ignored kinds, are these, in this order, and no others (brief set version 6; for a brief that must neither add
///   nor drop a section, where a layout container that wraps kept sections is not a new one);
/// - `contrast` (a pair the proposal names) with `at_least`;
/// - `no_change_kind` alone: the run declared a no-change answer of that kind (for a brief whose right answer is to
///   ask the person, a no-op of another kind, or an edit, fails it).
///
/// A flat struct rather than an enum, so an unknown or misspelt field is refused like everywhere else in a brief.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expect {
    /// A JSON pointer into the proposal's `tokens`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    /// The value the token must have; two strings compare without regard to case (`#15803D` is `#15803d`), two
    /// numbers by value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equals: Option<Value>,
    /// Values the token may have, compared as `equals`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub one_of: Option<Vec<Value>>,
    /// Values the token must not have, compared as `equals` (for a brief that asks for a change it cannot name
    /// exactly: the starter's value is listed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub none_of: Option<Vec<Value>>,
    /// The least the token (a number) or the pair's contrast may be.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_least: Option<Number>,
    /// The most the token (a number) may be.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_most: Option<Number>,
    /// Section kinds that must appear in this order in the result's sections (`kind#2`, the second of a kind, counts
    /// as `kind`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sections_in_order: Option<Vec<String>>,
    /// Section kinds the result's sections must be, in this order and no others (brief set version 6; `kind#2`
    /// counts as `kind`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sections_exactly: Option<Vec<String>>,
    /// With `sections_exactly`: kinds left out of the result's sections before comparing (layout containers).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ignoring: Option<Vec<String>>,
    /// With `sections_in_order`: with no other section between them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub adjacent: bool,
    /// A colour pair the proposal names, such as `light text on bg`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contrast: Option<String>,
    /// The kind of no-change answer the run must declare (brief set version 5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_change_kind: Option<NoChangeKind>,
}

impl Expect {
    /// Whether the rule has exactly one shape and only the fields that shape takes.
    ///
    /// # Errors
    /// What is wrong with the rule.
    pub fn validate(&self) -> Result<(), String> {
        let shapes = [
            self.token.is_some(),
            self.sections_in_order.is_some(),
            self.sections_exactly.is_some(),
            self.contrast.is_some(),
            self.no_change_kind.is_some(),
        ];
        if shapes.iter().filter(|s| **s).count() != 1 {
            return Err(
                "a rule sets exactly one of `token`, `sections_in_order`, `sections_exactly`, `contrast` and \
                 `no_change_kind`"
                    .into(),
            );
        }
        if self.no_change_kind.is_some()
            && (self.has_value_condition() || self.at_least.is_some() || self.adjacent)
        {
            return Err("`no_change_kind` takes no other field".into());
        }
        if let Some(t) = &self.token {
            if !t.starts_with('/') {
                return Err(format!(
                    "token `{t}` is not a JSON pointer (it starts with `/`)"
                ));
            }
            if self.equals.is_none()
                && self.one_of.is_none()
                && self.none_of.is_none()
                && self.at_least.is_none()
                && self.at_most.is_none()
            {
                return Err(format!("token `{t}` has no condition"));
            }
            if self.one_of.as_ref().is_some_and(Vec::is_empty)
                || self.none_of.as_ref().is_some_and(Vec::is_empty)
            {
                return Err(format!("token `{t}`: an empty `one_of` or `none_of`"));
            }
            if self.adjacent {
                return Err(format!(
                    "token `{t}`: `adjacent` is for `sections_in_order`"
                ));
            }
        }
        if let Some(s) = &self.sections_in_order {
            if s.is_empty() || s.iter().any(|k| k.trim().is_empty()) {
                return Err("`sections_in_order` needs at least one non-blank kind".into());
            }
            if self.has_value_condition() || self.at_least.is_some() {
                return Err("`sections_in_order` takes only `adjacent`".into());
            }
        }
        if let Some(s) = &self.sections_exactly {
            if s.is_empty() || s.iter().any(|k| k.trim().is_empty()) {
                return Err("`sections_exactly` needs at least one non-blank kind".into());
            }
            if self.has_value_condition() || self.at_least.is_some() || self.adjacent {
                return Err("`sections_exactly` takes only `ignoring`".into());
            }
            if self
                .ignoring
                .as_ref()
                .is_some_and(|i| i.is_empty() || i.iter().any(|k| k.trim().is_empty()))
            {
                return Err("`ignoring` needs at least one non-blank kind".into());
            }
        } else if self.ignoring.is_some() {
            return Err("`ignoring` is for `sections_exactly`".into());
        }
        if let Some(c) = &self.contrast {
            if self.at_least.is_none() {
                return Err(format!("contrast `{c}` has no `at_least`"));
            }
            if self.has_value_condition() || self.adjacent {
                return Err(format!("contrast `{c}` takes only `at_least`"));
            }
        }
        Ok(())
    }

    fn has_value_condition(&self) -> bool {
        self.equals.is_some()
            || self.one_of.is_some()
            || self.none_of.is_some()
            || self.at_most.is_some()
    }

    /// Whether the rule holds on `p`. A malformed rule (see [`Expect::validate`]) does not hold: a rule built in code
    /// has not been through the check a brief set gets when it is read.
    ///
    /// # Errors
    /// What the rule found instead, or what is wrong with the rule, for the reason a run was refused.
    pub fn holds(&self, p: &Proposal) -> Result<(), String> {
        self.validate()?;
        if let Some(t) = &self.token {
            let tokens = p
                .tokens
                .as_ref()
                .ok_or_else(|| "the host reported no tokens".to_owned())?;
            let v = tokens
                .pointer(t)
                .ok_or_else(|| format!("token `{t}` is not in the result"))?;
            return self.token_holds(t, v);
        }
        if let Some(want) = &self.sections_exactly {
            let ignored = |k: &&str| {
                self.ignoring
                    .as_ref()
                    .is_some_and(|i| i.iter().any(|x| x == k))
            };
            if section_kinds(p)
                .filter(|k| !ignored(k))
                .eq(want.iter().map(String::as_str))
            {
                return Ok(());
            }
            return Err(format!(
                "sections are not exactly {want:?}; the result has {:?}",
                p.sections
            ));
        }
        if let Some(order) = &self.sections_in_order {
            let kinds: Vec<&str> = section_kinds(p).collect();
            let found = if self.adjacent {
                kinds
                    .windows(order.len())
                    .any(|w| w.iter().zip(order).all(|(a, b)| *a == b))
            } else {
                let mut want = order.iter().peekable();
                for k in &kinds {
                    if want.peek().is_some_and(|w| w.as_str() == *k) {
                        want.next();
                    }
                }
                want.peek().is_none()
            };
            if found {
                return Ok(());
            }
            let how = if self.adjacent {
                "next to each other"
            } else {
                "in order"
            };
            return Err(format!(
                "sections {order:?} are not {how}; the result has {:?}",
                p.sections
            ));
        }
        if let (Some(pair), Some(min)) = (&self.contrast, &self.at_least) {
            let c = p
                .contrast
                .iter()
                .find(|c| &c.pair == pair)
                .ok_or_else(|| format!("contrast `{pair}` was not measured"))?;
            let min = min.as_f64().unwrap_or(f64::INFINITY);
            // A range check, so a NaN fails it too.
            if (min..=21.0).contains(&c.ratio) {
                return Ok(());
            }
            return Err(format!("contrast `{pair}` is {}, below {min}", c.ratio));
        }
        if let Some(want) = self.no_change_kind {
            return match p.no_change_kind {
                Some(got) if got == want => Ok(()),
                Some(got) => Err(format!(
                    "the run declared `{}`, not `{}`",
                    kind_name(got),
                    kind_name(want)
                )),
                None => Err(format!(
                    "the run made no no-change answer; the brief expects `{}`",
                    kind_name(want)
                )),
            };
        }
        Err("the rule has no shape".into())
    }

    fn token_holds(&self, t: &str, v: &Value) -> Result<(), String> {
        if let Some(want) = &self.equals
            && !same(v, want)
        {
            return Err(format!("token `{t}` is {v}, not {want}"));
        }
        if let Some(list) = &self.one_of
            && !list.iter().any(|w| same(v, w))
        {
            return Err(format!("token `{t}` is {v}, not one of {list:?}"));
        }
        if let Some(list) = &self.none_of
            && list.iter().any(|w| same(v, w))
        {
            return Err(format!("token `{t}` is still {v}"));
        }
        if self.at_least.is_some() || self.at_most.is_some() {
            let n = v
                .as_f64()
                .ok_or_else(|| format!("token `{t}` is {v}, not a number"))?;
            if let Some(min) = self.at_least.as_ref().and_then(Number::as_f64)
                && !(min..).contains(&n)
            {
                return Err(format!("token `{t}` is {n}, below {min}"));
            }
            if let Some(max) = self.at_most.as_ref().and_then(Number::as_f64)
                && !(..=max).contains(&n)
            {
                return Err(format!("token `{t}` is {n}, above {max}"));
            }
        }
        Ok(())
    }
}

/// The kinds of the proposal's sections, in order (`kind#2`, the second of a kind, is `kind`).
fn section_kinds(p: &Proposal) -> impl Iterator<Item = &str> {
    p.sections
        .iter()
        .map(|s| s.split_once('#').map_or(s.as_str(), |(k, _)| k))
}

/// `equals` comparison: strings without regard to ASCII case, numbers by value, anything else exactly.
fn same(v: &Value, want: &Value) -> bool {
    match (v, want) {
        (Value::String(a), Value::String(b)) => a.eq_ignore_ascii_case(b),
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        _ => v == want,
    }
}

/// A no-change kind as a brief writes it (`needs_input`), for a refusal's reason.
pub(crate) fn kind_name(k: NoChangeKind) -> &'static str {
    match k {
        NoChangeKind::AlreadyMet => "already_met",
        NoChangeKind::NeedsInput => "needs_input",
        NoChangeKind::Declined => "declined",
    }
}
