// SPDX-License-Identifier: Apache-2.0
//! A two-rung model ladder as a [`Harness`] ([`Ladder`]): the brief runs on a cheap model first; when a [`Trigger`]
//! rejects that output (or the run fails), the brief runs again **from the start** on a stronger model, and that
//! second output is the run's. The record keeps both rungs ([`Escalation`]), each priced by its own model.
//!
//! The trigger is what a host can know while serving a request, not the acceptance check: [`RuntimeCheck`] is the
//! structural check with the brief's `no_change_ok` set to false, because at runtime nothing says a request allows no
//! change. The acceptance check then judges the final output on the brief as written.

use crate::brief::Brief;
use crate::metrics::Escalation;
use crate::runner::{Harness, HarnessError, HarnessOutput};
use crate::structural::Structural;

/// Decides whether a first rung's output is kept.
pub trait Trigger {
    /// `None` keeps `out`; `Some(reason)` runs the second rung and records why.
    fn escalate(&self, brief: &Brief, out: &HarnessOutput) -> Option<String>;
}

/// The structural check as a runtime trigger: escalates every output the check refuses when the brief is taken not to
/// allow a no-change answer (a first rung that issues no operation escalates, whatever reason it gives).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RuntimeCheck(pub Structural);

impl Trigger for RuntimeCheck {
    fn escalate(&self, brief: &Brief, out: &HarnessOutput) -> Option<String> {
        let mut strict = brief.clone();
        strict.no_change_ok = false;
        self.0.check(&strict, out).err().map(|r| r.to_string())
    }
}

/// Two rungs: `first` on the arm's model, then `then` on `then_model` when `trigger` rejects the first output or the
/// first run fails. Two rungs only: `then` must not be a ladder itself (a configuration refuses such a chain, see
/// [`crate::config::SlotConfig::escalate_to`]).
pub struct Ladder<'a> {
    /// The cheap rung, run on the model the arm names.
    pub first: &'a dyn Harness,
    /// The strong rung.
    pub then: &'a dyn Harness,
    /// The strong rung's model id.
    pub then_model: String,
    /// What sends a run to the strong rung.
    pub trigger: &'a dyn Trigger,
}

impl Harness for Ladder<'_> {
    fn run(&self, brief: &Brief, model: &str, run: u32) -> Result<HarnessOutput, HarnessError> {
        let first = self.first.run(brief, model, run);
        let reason = match &first {
            Ok(out) => self.trigger.escalate(brief, out),
            Err(e) => Some(format!("first rung failed: {}", e.message)),
        };
        let Some(reason) = reason else {
            return first;
        };
        let base = match first {
            Ok(out) => out,
            Err(e) => e.partial,
        };
        let rung = |out: &HarnessOutput| Escalation {
            model: self.then_model.clone(),
            reason: reason.clone(),
            usage: out.usage,
            steps: out.steps,
            wall_ms: out.wall_ms,
        };
        match self.then.run(brief, &self.then_model, run) {
            Ok(out) => Ok(HarnessOutput {
                escalation: Some(Box::new(rung(&out))),
                artifact: out.artifact,
                valid_ops: out.valid_ops,
                total_ops: out.total_ops,
                usage: base.usage,
                steps: base.steps,
                wall_ms: base.wall_ms,
            }),
            Err(e) => Err(HarnessError::after(
                e.message,
                HarnessOutput {
                    usage: base.usage,
                    steps: base.steps,
                    wall_ms: base.wall_ms,
                    escalation: Some(Box::new(rung(&e.partial))),
                    ..HarnessOutput::default()
                },
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::brief::Split;
    use crate::metrics::{Purpose, TokenUsage};
    use crate::runner::{Acceptance, Arm, run_one};
    use crate::structural::{Contrast, PROPOSAL_VERSION, Proposal};

    /// Answers with a fixed output (or failure) and logs the model it was called with.
    struct Fixed {
        out: Result<HarnessOutput, String>,
        log: RefCell<Vec<String>>,
    }

    impl Harness for Fixed {
        fn run(&self, _: &Brief, model: &str, _: u32) -> Result<HarnessOutput, HarnessError> {
            self.log.borrow_mut().push(model.to_owned());
            match &self.out {
                Ok(o) => Ok(o.clone()),
                Err(m) => Err(HarnessError::after(m.clone(), spent(5, 1, 7))),
            }
        }
    }

    fn fixed(out: Result<HarnessOutput, String>) -> Fixed {
        Fixed {
            out,
            log: RefCell::new(Vec::new()),
        }
    }

    fn spent(input: u64, steps: u32, wall_ms: u64) -> HarnessOutput {
        HarnessOutput {
            usage: TokenUsage {
                input_tokens: input,
                ..TokenUsage::default()
            },
            steps,
            wall_ms,
            ..HarnessOutput::default()
        }
    }

    fn proposal(sections: &[&str], reason: Option<&str>) -> String {
        serde_json::to_string(&Proposal {
            proposal: PROPOSAL_VERSION,
            errors: Vec::new(),
            required_sections: vec!["hero".into()],
            sections: sections.iter().map(|s| (*s).to_owned()).collect(),
            contrast: vec![Contrast {
                pair: "text/bg".into(),
                ratio: 7.0,
            }],
            no_change_reason: reason.map(str::to_owned),
            tokens: None,
        })
        .unwrap_or_default()
    }

    fn output(artifact: String, ops: u32, input: u64) -> HarnessOutput {
        HarnessOutput {
            artifact,
            valid_ops: ops,
            total_ops: ops,
            ..spent(input, 2, 100)
        }
    }

    fn brief(no_change_ok: bool) -> Brief {
        Brief {
            id: "plain-01".into(),
            split: Split::Measurement,
            site_context: "site".into(),
            text: "warm it".into(),
            allowed_models: vec!["cheap".into()],
            acceptance: "structural".into(),
            fault: None,
            no_change_ok,
            expect: Vec::new(),
        }
    }

    struct Accepts;

    impl Acceptance for Accepts {
        fn handles(&self, _: &str) -> bool {
            true
        }

        fn accepts(&self, brief: &Brief, out: &HarnessOutput) -> bool {
            Structural::default().check(brief, out).is_ok()
        }
    }

    fn ladder<'a>(first: &'a Fixed, then: &'a Fixed, t: &'a RuntimeCheck) -> Ladder<'a> {
        Ladder {
            first,
            then,
            then_model: "strong-model".into(),
            trigger: t,
        }
    }

    #[test]
    fn a_passing_first_rung_is_kept_and_the_second_never_runs() {
        let first = fixed(Ok(output(proposal(&["hero"], None), 1, 10)));
        let then = fixed(Ok(output(proposal(&["hero"], None), 1, 99)));
        let t = RuntimeCheck::default();
        let out = ladder(&first, &then, &t).run(&brief(false), "cheap-model", 0);
        assert_eq!(out.ok(), first.out.clone().ok());
        assert_eq!(*first.log.borrow(), ["cheap-model"]);
        assert!(then.log.borrow().is_empty());
    }

    #[test]
    fn a_rejected_first_rung_escalates_from_the_start_and_keeps_both_rungs() {
        // The cheap rung drops a required section; the strong rung keeps it.
        let first = fixed(Ok(output(proposal(&["faq"], None), 3, 10)));
        let then = fixed(Ok(output(proposal(&["hero"], None), 1, 99)));
        let t = RuntimeCheck::default();
        let out = ladder(&first, &then, &t)
            .run(&brief(false), "cheap-model", 2)
            .unwrap_or_default();
        assert_eq!(*then.log.borrow(), ["strong-model"]);
        // The second rung's artifact and op counts; the first rung's usage on the record, the second's in escalation.
        assert_eq!(out.artifact, proposal(&["hero"], None));
        assert_eq!(
            (
                out.valid_ops,
                out.usage.input_tokens,
                out.steps,
                out.wall_ms
            ),
            (1, 10, 2, 100)
        );
        let e = out
            .escalation
            .map(|e| (e.model, e.usage.input_tokens, e.steps, e.reason));
        let Some((model, input, steps, reason)) = e else {
            panic!("the run did not escalate");
        };
        assert_eq!((model.as_str(), input, steps), ("strong-model", 99, 2));
        assert!(reason.contains("hero"), "{reason}");
    }

    #[test]
    fn a_run_whose_first_rung_fails_the_check_is_accepted_on_the_second() {
        let first = fixed(Ok(output(proposal(&["faq"], None), 3, 10)));
        let then = fixed(Ok(output(proposal(&["hero"], None), 1, 99)));
        let t = RuntimeCheck::default();
        let arm = Arm {
            name: "new.cheap".into(),
            slot: "cheap".into(),
            model: "cheap-model".into(),
            harness: &ladder(&first, &then, &t),
        };
        let rec = run_one(&brief(false), &arm, &Accepts, 0, Purpose::Measure);
        assert!(rec.accepted, "{rec:?}");
        assert_eq!((rec.valid_ops, rec.usage.input_tokens), (1, 10));
        assert_eq!(
            rec.escalation.map(|e| (e.model, e.usage.input_tokens)),
            Some(("strong-model".into(), 99))
        );
    }

    #[test]
    fn a_no_change_answer_escalates_even_on_a_brief_that_allows_it() {
        // At runtime nobody knows the brief allows no change: the reasoned no-op escalates.
        let no_op = output(proposal(&["hero"], Some("already warm")), 0, 10);
        let first = fixed(Ok(no_op.clone()));
        let then = fixed(Ok(no_op));
        let t = RuntimeCheck::default();
        let b = brief(true);
        let arm = Arm {
            name: "new.cheap".into(),
            slot: "cheap".into(),
            model: "cheap-model".into(),
            harness: &ladder(&first, &then, &t),
        };
        let rec = run_one(&b, &arm, &Accepts, 0, Purpose::Measure);
        assert_eq!(*then.log.borrow(), ["strong-model"]);
        // The acceptance check judges the final answer on the brief as written: the strong rung's reasoned no-op passes.
        assert!(rec.accepted, "{rec:?}");
        assert_eq!(rec.escalation.map(|e| e.model), Some("strong-model".into()));
        assert_eq!(rec.model, "cheap-model");
    }

    #[test]
    fn a_failed_first_rung_escalates_and_its_spend_is_kept() {
        let first = fixed(Err("provider down".into()));
        let then = fixed(Ok(output(proposal(&["hero"], None), 1, 99)));
        let t = RuntimeCheck::default();
        let out = ladder(&first, &then, &t)
            .run(&brief(false), "cheap-model", 0)
            .unwrap_or_default();
        assert_eq!((out.usage.input_tokens, out.steps, out.wall_ms), (5, 1, 7));
        let e = out.escalation.map(|e| (e.reason, e.usage.input_tokens));
        assert_eq!(e, Some(("first rung failed: provider down".into(), 99)));
    }

    #[test]
    fn a_failed_second_rung_is_a_failed_run_billed_for_both_rungs() {
        let first = fixed(Ok(output(proposal(&["faq"], None), 1, 10)));
        let then = fixed(Err("timeout".into()));
        let t = RuntimeCheck::default();
        let arm = Arm {
            name: "new.cheap".into(),
            slot: "cheap".into(),
            model: "cheap-model".into(),
            harness: &ladder(&first, &then, &t),
        };
        let rec = run_one(&brief(false), &arm, &Accepts, 0, Purpose::Measure);
        assert!(!rec.accepted);
        assert_eq!(rec.error.as_deref(), Some("timeout"));
        assert_eq!(rec.usage.input_tokens, 10);
        assert_eq!(
            rec.escalation
                .map(|e| (e.usage.input_tokens, e.steps, e.wall_ms)),
            Some((5, 1, 7))
        );
    }
}
