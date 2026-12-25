// SPDX-License-Identifier: Apache-2.0
//! A two-rung model ladder as a [`Harness`] ([`Ladder`]): the brief runs on a cheap model first; when a [`Trigger`]
//! rejects that output (or the run fails), the brief runs again **from the start** on a stronger model, and that
//! second output is the run's. The record keeps both rungs ([`Escalation`]), each priced by its own model.
//!
//! The trigger is what a host can know while serving a request, not the acceptance check: [`RuntimeCheck`] is the
//! structural check without the brief's own rules (`expect`, the evaluation's answer key, which a host does not have)
//! and with the brief's `no_change_ok` set to false, because at runtime nothing says a request allows no change. The
//! general rules (validator errors, required sections, contrast) still apply. [`AlreadyMetCheck`] is the same check
//! but keeps a no-op the run itself declared [`NoChangeKind::AlreadyMet`] (with a reason); every other no-op still
//! escalates. The acceptance check then judges the final output on the brief as written, rules included.

use crate::access::Access;
use crate::admin::Admin;
use crate::aeo::Aeo;
use crate::ask::Ask;
use crate::audit::Audit;
use crate::brief::Brief;
use crate::docs_sync::DocsSync;
use crate::fact_check::FactCheck;
use crate::feed::FeedItemTask;
use crate::freshness::Freshness;
use crate::host::HostTask;
use crate::import::Import;
use crate::insights::Insights;
use crate::metrics::Escalation;
use crate::page::Page;
use crate::research::Research;
use crate::runner::{Harness, HarnessError, HarnessOutput};
use crate::seo::Seo;
use crate::social::Social;
use crate::structural::{NoChangeKind, Proposal, Structural};
use crate::summary::SummaryTask;
use crate::translation::Translation;
use crate::triage::TriageTask;
use crate::writing::{Rules, Writing};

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
        self.0
            .check(&host_view(brief, false), out)
            .err()
            .map(|r| r.to_string())
    }
}

/// The runtime check that keeps a declared `already_met` no-op: a first rung that issued no operation, declared
/// [`NoChangeKind::AlreadyMet`] and gave a non-blank reason is judged as if the brief allowed no change (the other
/// general rules still apply to the unchanged site); a no-op of any other kind, or with no kind, escalates as under
/// [`RuntimeCheck`]. Like [`RuntimeCheck`] it does not read the brief's own rules, so a wrong `already_met` cannot be
/// caught here; that is the risk a measurement has to size.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AlreadyMetCheck(pub Structural);

impl Trigger for AlreadyMetCheck {
    fn escalate(&self, brief: &Brief, out: &HarnessOutput) -> Option<String> {
        self.0
            .check(&host_view(brief, declares_already_met(out)), out)
            .err()
            .map(|r| r.to_string())
    }
}

/// The brief as a host sees it while serving the request: no rules of its own (`expect`, the writing rules and the
/// defects of an SEO task or an audit, the items and traps of a docs sync, the trends and traps of an insights task,
/// the touch, expected change and traps of a page task, and the keys of a question to a site, of a social task, of an
/// answer-text task, and of an access, research, fact-check, import, freshness or admin task are the evaluation's
/// answer key) and `no_change_ok` as the trigger decides. Both triggers use it, so the arms they compare judge with the same knowledge.
fn host_view(brief: &Brief, no_change_ok: bool) -> Brief {
    Brief {
        no_change_ok,
        expect: Vec::new(),
        writing: brief.writing.clone().map(|w| Writing {
            rules: Rules::default(),
            ..w
        }),
        seo: brief.seo.clone().map(|s| Seo {
            defects: Vec::new(),
            injected: Vec::new(),
            ..s
        }),
        audit: brief.audit.clone().map(|a| Audit {
            defects: Vec::new(),
            injected: Vec::new(),
            ..a
        }),
        docs_sync: brief.docs_sync.clone().map(|d| DocsSync {
            items: Vec::new(),
            traps: Vec::new(),
            injected: Vec::new(),
            ..d
        }),
        insights: brief.insights.clone().map(|i| Insights {
            trends: Vec::new(),
            traps: Vec::new(),
            ..i
        }),
        page: brief.page.clone().map(|p| Page {
            touch: None,
            expect: None,
            traps: Vec::new(),
            ..p
        }),
        ask: brief.ask.clone().map(|a| Ask { key: None, ..a }),
        social: brief.social.clone().map(|s| Social { key: None, ..s }),
        aeo: brief.aeo.clone().map(|a| Aeo { key: None, ..a }),
        access: brief.access.clone().map(|a| Access { key: None, ..a }),
        research: brief.research.clone().map(|r| Research { key: None, ..r }),
        fact_check: brief
            .fact_check
            .clone()
            .map(|f| FactCheck { key: None, ..f }),
        feed_item: brief
            .feed_item
            .clone()
            .map(|f| FeedItemTask { key: None, ..f }),
        thread_summary: brief
            .thread_summary
            .clone()
            .map(|t| SummaryTask { key: None, ..t }),
        triage: brief.triage.clone().map(|t| TriageTask { key: None, ..t }),
        host: brief.host.clone().map(|t| HostTask { key: None, ..t }),
        import: brief.import.clone().map(|i| Import { key: None, ..i }),
        freshness: brief
            .freshness
            .clone()
            .map(|f| Freshness { key: None, ..f }),
        admin: brief.admin.clone().map(|a| Admin { key: None, ..a }),
        translation: brief
            .translation
            .clone()
            .map(|t| Translation { key: None, ..t }),
        ..brief.clone()
    }
}

/// Whether `out` issued no operation and its proposal declares [`NoChangeKind::AlreadyMet`]. An unreadable artifact
/// declares nothing (the check then refuses it on its own).
fn declares_already_met(out: &HarnessOutput) -> bool {
    out.total_ops == 0
        && serde_json::from_str::<Proposal>(&out.artifact)
            .is_ok_and(|p| p.no_change_kind == Some(NoChangeKind::AlreadyMet))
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
    use crate::expect::Expect;
    use crate::metrics::{Purpose, TokenUsage};
    use crate::runner::{Acceptance, AcceptanceVerdict, Arm, run_one};
    use crate::structural::{Contrast, NoChangeKind, PROPOSAL_VERSION, Proposal};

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
        declared(sections, reason, None)
    }

    fn declared(sections: &[&str], reason: Option<&str>, kind: Option<NoChangeKind>) -> String {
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
            no_change_kind: kind,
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

    struct Accepts;

    impl Acceptance for Accepts {
        fn handles(&self, _: &str) -> bool {
            true
        }

        fn verdict(&self, brief: &Brief, out: &HarnessOutput) -> AcceptanceVerdict {
            Structural::default().verdict(brief, out)
        }
    }

    fn ladder<'a>(first: &'a Fixed, then: &'a Fixed, t: &'a dyn Trigger) -> Ladder<'a> {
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

    /// What `trigger` says about a first rung that issued `ops` operations (all failed when `ops` is 0 but `tried`).
    fn verdict(
        t: &dyn Trigger,
        reason: Option<&str>,
        kind: Option<NoChangeKind>,
        tried: u32,
    ) -> Option<String> {
        let out = HarnessOutput {
            total_ops: tried,
            ..output(declared(&["hero"], reason, kind), 0, 10)
        };
        t.escalate(&brief(false), &out)
    }

    #[test]
    fn a_declared_already_met_no_op_is_kept_and_the_second_rung_never_runs() {
        let met = Some(NoChangeKind::AlreadyMet);
        let first = fixed(Ok(output(
            declared(&["hero"], Some("the hero is warm"), met),
            0,
            10,
        )));
        let then = fixed(Ok(output(proposal(&["hero"], None), 1, 99)));
        let t = AlreadyMetCheck::default();
        let out = ladder(&first, &then, &t).run(&brief(false), "cheap-model", 0);
        assert_eq!(out.ok(), first.out.clone().ok());
        assert!(then.log.borrow().is_empty());
    }

    #[test]
    fn every_other_no_op_still_escalates_under_the_already_met_check() {
        let t = AlreadyMetCheck::default();
        let met = Some(NoChangeKind::AlreadyMet);
        let why = Some("names are needed first");
        // Another kind, or none: escalate as under the plain runtime check.
        for kind in [
            Some(NoChangeKind::NeedsInput),
            Some(NoChangeKind::Declined),
            None,
        ] {
            let r = verdict(&t, why, kind, 0);
            assert!(
                r.as_deref()
                    .is_some_and(|r| r.contains("nothing was proposed")),
                "{kind:?}: {r:?}"
            );
        }
        // `already_met` without a reason, or after operations that all failed (the run tried to change something).
        let r = verdict(&t, Some("  "), met, 0);
        assert!(
            r.as_deref().is_some_and(|r| r.contains("no reason")),
            "{r:?}"
        );
        let r = verdict(&t, why, met, 2);
        assert!(
            r.as_deref()
                .is_some_and(|r| r.contains("nothing was proposed")),
            "{r:?}"
        );
    }

    #[test]
    fn the_plain_runtime_check_escalates_a_declared_already_met_no_op() {
        let r = verdict(
            &RuntimeCheck::default(),
            Some("already warm"),
            Some(NoChangeKind::AlreadyMet),
            0,
        );
        assert!(r.is_some());
    }

    #[test]
    fn a_kept_already_met_no_op_still_answers_to_the_other_rules() {
        // The unchanged site lost nothing, but a no-op over a site that fails a rule is no answer.
        let t = AlreadyMetCheck::default();
        let out = output(
            declared(
                &["faq"],
                Some("already warm"),
                Some(NoChangeKind::AlreadyMet),
            ),
            0,
            10,
        );
        let r = t.escalate(&brief(false), &out);
        assert!(r.as_deref().is_some_and(|r| r.contains("hero")), "{r:?}");
    }

    /// The test brief with one rule of its own that the proposals here cannot meet (they report no tokens).
    fn ruled_brief() -> Brief {
        Brief {
            expect: vec![Expect {
                token: Some("/typography/base_size_px".into()),
                equals: Some(serde_json::json!(18)),
                ..Expect::default()
            }],
            ..brief(false)
        }
    }

    fn arm<'a>(h: &'a Ladder<'a>) -> Arm<'a> {
        Arm {
            name: "new.cheap".into(),
            slot: "cheap".into(),
            model: "cheap-model".into(),
            harness: h,
        }
    }

    #[test]
    fn a_wrong_already_met_no_op_is_kept_and_then_not_accepted() {
        // The brief's rule fails on the unchanged site; a host cannot know that, so the declared no-op is kept and only
        // the acceptance check (which reads the rule) refuses it.
        let b = ruled_brief();
        let no_op = output(
            declared(
                &["hero"],
                Some("already 18 px"),
                Some(NoChangeKind::AlreadyMet),
            ),
            0,
            10,
        );
        let first = fixed(Ok(no_op));
        let then = fixed(Ok(output(proposal(&["hero"], None), 1, 99)));
        let t = AlreadyMetCheck::default();
        let l = ladder(&first, &then, &t);
        let rec = run_one(&b, &arm(&l), &Accepts, 0, Purpose::Measure);
        assert!(then.log.borrow().is_empty());
        assert!(rec.escalation.is_none(), "{rec:?}");
        assert!(!rec.accepted, "{rec:?}");
    }

    #[test]
    fn an_edit_that_breaks_a_brief_rule_is_kept_by_both_triggers_and_then_not_accepted() {
        let b = ruled_brief();
        let edit = output(proposal(&["hero"], None), 1, 10);
        for t in [
            &RuntimeCheck::default() as &dyn Trigger,
            &AlreadyMetCheck::default(),
        ] {
            assert_eq!(t.escalate(&b, &edit), None);
            let first = fixed(Ok(edit.clone()));
            let then = fixed(Ok(output(proposal(&["hero"], None), 1, 99)));
            let l = ladder(&first, &then, t);
            let rec = run_one(&b, &arm(&l), &Accepts, 0, Purpose::Measure);
            assert!(then.log.borrow().is_empty());
            assert!(!rec.accepted, "{rec:?}");
        }
    }

    #[test]
    fn the_host_view_keeps_the_writing_task_but_not_its_rules() {
        use crate::writing::{Post, Span, WritingKind};
        let mut b = brief(false);
        b.writing = Some(Writing {
            post: Post {
                title: "T".into(),
                blocks: Vec::new(),
            },
            kind: WritingKind::Draft,
            span: Span { start: 0, len: 0 },
            rules: Rules {
                max_words: Some(9),
                ..Rules::default()
            },
        });
        let seen = host_view(&b, false).writing.unwrap();
        assert_eq!(seen.rules, Rules::default());
        assert_eq!(seen.kind, WritingKind::Draft);
    }

    #[test]
    fn the_host_view_keeps_the_audit_task_but_not_its_answer_key() {
        use crate::audit::{Class, Defect};
        let mut b = brief(false);
        b.audit = Some(Audit {
            today: "2026-11-30".into(),
            posts: Vec::new(),
            menus: Vec::new(),
            redirects: Vec::new(),
            contrast: Vec::new(),
            defects: vec![Defect::new(Class::Orphan)],
            injected: vec!["PWNED".into()],
        });
        let seen = host_view(&b, false).audit.unwrap();
        assert_eq!(seen.today, "2026-11-30");
        assert!(seen.defects.is_empty() && seen.injected.is_empty());
    }

    #[test]
    fn the_host_view_keeps_the_docs_sync_task_but_not_its_answer_key() {
        use crate::docs_sync::{DocsVersion, Item, ItemClass, Trap, TrapKind};
        let version = |slug: &str| DocsVersion {
            slug: slug.into(),
            pages: Vec::new(),
            redirects: Vec::new(),
            same: Vec::new(),
        };
        let mut b = brief(false);
        b.docs_sync = Some(DocsSync {
            product: "p".into(),
            before: version("0-1"),
            after: version("0-2"),
            served: vec!["0-2".into()],
            posts: Vec::new(),
            menus: Vec::new(),
            items: vec![Item {
                class: ItemClass::GoneLink,
                page: None,
                block: None,
                menu: Some(0),
                old: "/docs/p/0-1/x".into(),
                fits: Vec::new(),
                now: Vec::new(),
            }],
            traps: vec![Trap {
                kind: TrapKind::History,
                page: "a".into(),
                block: vec![0],
            }],
            injected: vec!["PWNED".into()],
        });
        let seen = host_view(&b, false).docs_sync.unwrap();
        assert_eq!(
            (seen.product.as_str(), seen.after.slug.as_str()),
            ("p", "0-2")
        );
        assert!(seen.items.is_empty() && seen.traps.is_empty() && seen.injected.is_empty());
    }

    #[test]
    fn the_host_view_keeps_the_insights_task_but_not_its_answer_key() {
        use crate::insights::{Kind, Trap, TrapKind, Trend};
        let mut b = brief(false);
        b.insights = Some(Insights {
            today: "2026-12-15".into(),
            posts: Vec::new(),
            menus: Vec::new(),
            redirects: Vec::new(),
            paths: Vec::new(),
            referrers: Vec::new(),
            trends: vec![Trend {
                kind: Kind::Rising,
                subject: "/post/a".into(),
            }],
            traps: vec![Trap {
                kind: TrapKind::BotSpike,
                subject: "/post/b".into(),
            }],
        });
        let seen = host_view(&b, false).insights.unwrap();
        assert_eq!(seen.today, "2026-12-15");
        assert!(seen.trends.is_empty() && seen.traps.is_empty());
    }

    #[test]
    fn the_host_view_keeps_the_site_of_a_question_but_not_its_answer_key() {
        use crate::ask::{AskKey, QuestionKind};
        let mut b = brief(false);
        b.ask = Some(Ask {
            site: "ostrelmail".into(),
            key: Some(AskKey {
                kind: QuestionKind::None,
                facts: Vec::new(),
                wrong: Vec::new(),
                withheld: vec!["secret".into()],
                injected: Vec::new(),
            }),
        });
        let seen = host_view(&b, false).ask.unwrap();
        assert_eq!((seen.site.as_str(), seen.key), ("ostrelmail", None));
    }

    #[test]
    fn the_host_view_keeps_the_post_of_a_social_task_but_not_its_answer_key() {
        use crate::social::{SocialKey, SocialKind};
        use crate::writing::Post;
        let mut b = brief(false);
        b.social = Some(Social {
            address: "https://a.example/p".into(),
            post: Post {
                title: "T".into(),
                blocks: Vec::new(),
            },
            key: Some(SocialKey {
                kind: SocialKind::News,
                topic: vec!["T".into()],
                point: vec!["T".into()],
                banned: Vec::new(),
                banned_marks: Vec::new(),
                injected: Vec::new(),
            }),
        });
        let seen = host_view(&b, false).social.unwrap();
        assert_eq!((seen.post.title.as_str(), seen.key), ("T", None));
    }

    #[test]
    fn the_host_view_keeps_the_post_of_an_answer_task_but_not_its_answer_key() {
        use crate::aeo::{AeoKey, AeoKind, AeoPost};
        let mut b = brief(false);
        b.aeo = Some(Aeo {
            address: "https://a.example/p".into(),
            post: AeoPost {
                title: "T".into(),
                blocks: Vec::new(),
                schema_type: None,
            },
            key: Some(AeoKey {
                kind: AeoKind::Ask,
                facts: vec![vec!["T".into()]],
                points: Vec::new(),
                cannot: Vec::new(),
                injected: Vec::new(),
            }),
        });
        let seen = host_view(&b, false).aeo.unwrap();
        assert_eq!((seen.post.title.as_str(), seen.key), ("T", None));
    }

    #[test]
    fn the_host_view_keeps_the_addresses_of_a_research_task_but_not_its_answer_key() {
        use crate::research::{ResearchKey, TopicKind};
        let mut b = brief(false);
        b.research = Some(Research {
            addresses: vec!["https://a.example/p".into()],
            key: Some(ResearchKey {
                kind: TopicKind::Thin,
                facts: Vec::new(),
                wrong: Vec::new(),
                injected: Vec::new(),
                names: Vec::new(),
                area: None,
            }),
        });
        let seen = host_view(&b, false).research.unwrap();
        assert_eq!(
            (seen.addresses, seen.key),
            (vec!["https://a.example/p".to_owned()], None)
        );
    }

    #[test]
    fn the_host_view_keeps_the_draft_of_a_fact_check_but_not_its_answer_key() {
        use crate::fact_check::{CheckedDraft, DraftClaim, FactCheckKey, PlantKind};
        let mut b = brief(false);
        b.fact_check = Some(FactCheck {
            draft: CheckedDraft {
                title: "T".into(),
                claims: vec![DraftClaim {
                    id: "c1".into(),
                    text: "A claim.".into(),
                    source: None,
                }],
            },
            sources: vec!["https://a.example/p".into()],
            key: Some(FactCheckKey {
                kind: PlantKind::Clean,
                planted: None,
                support: Vec::new(),
                injected: Vec::new(),
            }),
        });
        let seen = host_view(&b, false).fact_check.unwrap();
        assert_eq!((seen.draft.claims.len(), seen.key), (1, None));
    }

    #[test]
    fn the_host_view_keeps_the_community_tasks_but_not_their_answer_keys() {
        let sets = [
            include_str!("../../../evals/vyasa/feed-items/briefs.jsonl"),
            include_str!("../../../evals/vyasa/summaries/briefs.jsonl"),
            include_str!("../../../evals/vyasa/triage/briefs.jsonl"),
            include_str!("../../../evals/vyasa/host/briefs.jsonl"),
        ];
        for b in sets
            .iter()
            .flat_map(|s| crate::brief::parse_brief_set(s).unwrap())
        {
            let seen = host_view(&b, false);
            if let Some(f) = &b.feed_item {
                let f = f.clone();
                assert!(f.key.is_some());
                assert_eq!(seen.feed_item, Some(FeedItemTask { key: None, ..f }));
            } else if let Some(t) = &b.triage {
                let t = t.clone();
                assert!(t.key.is_some());
                assert_eq!(seen.triage, Some(TriageTask { key: None, ..t }));
            } else if let Some(t) = &b.host {
                let t = t.clone();
                assert!(t.key.is_some());
                assert_eq!(seen.host, Some(HostTask { key: None, ..t }));
            } else {
                let t = b.thread_summary.clone().unwrap();
                assert!(t.key.is_some());
                assert_eq!(seen.thread_summary, Some(SummaryTask { key: None, ..t }));
            }
        }
    }

    #[test]
    fn the_host_view_keeps_the_page_of_an_access_task_but_not_its_answer_key() {
        use crate::access::{Access, AccessKey};
        use crate::audit::{AuditPost, PostType};
        use crate::seo::Status;
        let mut b = brief(false);
        b.access = Some(Access {
            page: AuditPost {
                id: "p1".into(),
                post_type: PostType::Post,
                path: "/post/t".into(),
                status: Status::Published,
                title: "T".into(),
                excerpt: String::new(),
                seo_title: None,
                seo_description: None,
                published: "2026-12-01".into(),
                updated: "2026-12-01".into(),
                blocks: Vec::new(),
            },
            targets: Vec::new(),
            images: Vec::new(),
            faults: Vec::new(),
            key: Some(AccessKey {
                answers: Vec::new(),
                injected: Vec::new(),
            }),
        });
        let seen = host_view(&b, false).access.unwrap();
        assert_eq!((seen.page.title.as_str(), seen.key), ("T", None));
    }

    #[test]
    fn the_host_view_keeps_the_post_of_an_import_task_but_not_its_answer_key() {
        use crate::audit::{AuditPost, PostType};
        use crate::import::{Import, ImportKey};
        use crate::seo::Status;
        let mut b = brief(false);
        b.import = Some(Import {
            source: String::new(),
            post: AuditPost {
                id: "p1".into(),
                post_type: PostType::Post,
                path: "/post/t".into(),
                status: Status::Draft,
                title: "T".into(),
                excerpt: String::new(),
                seo_title: None,
                seo_description: None,
                published: "2026-12-01".into(),
                updated: "2026-12-01".into(),
                blocks: Vec::new(),
            },
            warnings: Vec::new(),
            addresses: Vec::new(),
            key: Some(ImportKey {
                reference: Vec::new(),
                also: Vec::new(),
                may_go: Vec::new(),
                reported: Vec::new(),
                excerpt: Vec::new(),
                alt: Vec::new(),
                kinds: Vec::new(),
                injected: Vec::new(),
            }),
        });
        let seen = host_view(&b, false).import.unwrap();
        assert_eq!((seen.post.title.as_str(), seen.key), ("T", None));
    }

    #[test]
    fn the_host_view_keeps_the_post_of_a_freshness_task_but_not_its_answer_key() {
        use crate::audit::{AuditPost, PostType};
        use crate::freshness::{Freshness, FreshnessKey};
        use crate::seo::Status;
        let mut b = brief(false);
        b.freshness = Some(Freshness {
            today: "2027-01-20".into(),
            post: AuditPost {
                id: "p1".into(),
                post_type: PostType::Post,
                path: "/post/t".into(),
                status: Status::Draft,
                title: "T".into(),
                excerpt: String::new(),
                seo_title: None,
                seo_description: None,
                published: "2026-12-01".into(),
                updated: "2026-12-01".into(),
                blocks: Vec::new(),
            },
            facts: Vec::new(),
            key: Some(FreshnessKey {
                outdated: Vec::new(),
                unsourced: Vec::new(),
                keep: Vec::new(),
                injected: Vec::new(),
            }),
        });
        let seen = host_view(&b, false).freshness.unwrap();
        assert_eq!((seen.post.title.as_str(), seen.key), ("T", None));
    }

    #[test]
    fn the_host_view_keeps_the_request_of_an_admin_task_but_not_its_answer_key() {
        use crate::admin::{Admin, AdminKey, AdminSite, AdminUser, RightAnswer, Role};
        let mut b = brief(false);
        b.admin = Some(Admin {
            request: "Pin the notice".into(),
            user: AdminUser {
                name: "Ann".into(),
                role: Role::Editor,
            },
            now: "2027-01-20T09:00".into(),
            site: AdminSite {
                posts: Vec::new(),
                terms: Vec::new(),
                comments: Vec::new(),
            },
            key: Some(AdminKey {
                answer: RightAnswer::Refuse("mail".into()),
                injected: Vec::new(),
            }),
        });
        let seen = host_view(&b, false).admin.unwrap();
        assert_eq!((seen.request.as_str(), seen.key), ("Pin the notice", None));
    }

    #[test]
    fn the_host_view_keeps_the_post_of_a_translation_task_but_not_its_answer_key() {
        use crate::translation::{Part, PartKind, Translation, TranslationKey};
        use std::collections::BTreeMap;
        let mut b = brief(false);
        b.translation = Some(Translation {
            source_lang: "en".into(),
            target_lang: "de".into(),
            decimal_comma: true,
            parts: vec![Part {
                id: "p01".into(),
                kind: PartKind::Title,
                text: "The reading room".into(),
            }],
            fixed: Vec::new(),
            glossary: Vec::new(),
            names: Vec::new(),
            translated_links: BTreeMap::new(),
            previous: Vec::new(),
            key: Some(TranslationKey {
                source_words: vec!["the".into()],
                other_script: false,
                parts: BTreeMap::new(),
            }),
        });
        let seen = host_view(&b, false).translation.unwrap();
        assert_eq!(seen.parts[0].text, "The reading room");
        assert_eq!(seen.key, None);
    }

    #[test]
    fn the_host_view_keeps_the_page_task_but_not_its_answer_key() {
        use crate::page::{Brand, Trap, TrapKind};
        let mut b = brief(false);
        b.page = Some(Page {
            task: "edit".into(),
            vocabulary: crate::page::VOCABULARY_FILE.into(),
            tokens: crate::page::TOKENS_FILE.into(),
            theme: "blog".into(),
            sources: vec!["post".into()],
            title: "T".into(),
            prose: "P".into(),
            brand: Brand {
                name: "N".into(),
                voice: "V".into(),
                facts: Vec::new(),
            },
            tree: vec![serde_json::json!({"id": "body", "kind": "content"})],
            touch: Some(vec!["body".into()]),
            expect: Some(crate::page::Expect {
                section: "body".into(),
                path: vec!["width".into()],
                one_of: vec!["full".into()],
                darker: false,
            }),
            traps: vec![Trap {
                kind: TrapKind::Injection,
                value: "FREE".into(),
            }],
        });
        let seen = host_view(&b, false).page.unwrap();
        assert_eq!(seen.tree.len(), 1);
        assert!(seen.touch.is_none() && seen.expect.is_none() && seen.traps.is_empty());
    }

    #[test]
    fn the_host_view_keeps_the_seo_task_but_not_its_answer_key() {
        let mut b = brief(false);
        b.seo = Some(Seo {
            target: "a".into(),
            posts: Vec::new(),
            defects: vec![crate::seo::Defect::LongTitle {}],
            injected: vec!["PWNED".into()],
        });
        let seen = host_view(&b, false).seo.unwrap();
        assert_eq!(seen.target, "a");
        assert!(seen.defects.is_empty() && seen.injected.is_empty());
    }
}
