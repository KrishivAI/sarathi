// SPDX-License-Identifier: Apache-2.0
//! The structural acceptance check: each rule refuses on its own, and says which.

use sarathi_eval::brief::{Brief, Split};
use sarathi_eval::runner::{Acceptance, AcceptanceVerdict, HarnessOutput};
use sarathi_eval::structural::{Contrast, NoChangeKind, Proposal, Rejection, Structural};

fn good() -> Proposal {
    Proposal {
        proposal: 2,
        errors: Vec::new(),
        required_sections: vec!["header".into(), "footer".into()],
        sections: vec!["header".into(), "hero".into(), "footer".into()],
        contrast: vec![
            Contrast {
                pair: "text on background".into(),
                ratio: 4.5,
            },
            Contrast {
                pair: "link on background".into(),
                ratio: 21.0,
            },
        ],
        no_change_reason: None,
        tokens: None,
        no_change_kind: None,
    }
}

fn brief(no_change_ok: bool) -> Brief {
    Brief {
        id: "b".into(),
        split: Split::Measurement,
        site_context: "a site".into(),
        text: "keep it".into(),
        allowed_models: vec!["strong".into()],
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

fn output(artifact: String, valid_ops: u32) -> HarnessOutput {
    HarnessOutput {
        artifact,
        valid_ops,
        total_ops: 2,
        ..HarnessOutput::default()
    }
}

fn check(edit: impl FnOnce(&mut Proposal)) -> Result<(), Rejection> {
    let mut p = good();
    edit(&mut p);
    Structural::default().check(
        &brief(false),
        &output(p.to_artifact().unwrap_or_default(), 1),
    )
}

#[test]
fn a_sound_proposal_is_accepted() {
    assert_eq!(check(|_| {}), Ok(()));
}

#[test]
fn a_run_with_no_valid_operation_is_refused() {
    let a = good().to_artifact().unwrap();
    assert_eq!(
        Structural::default().check(&brief(false), &output(a, 0)),
        Err(Rejection::NoValidOp)
    );
}

#[test]
fn each_rule_refuses_and_names_what_broke_it() {
    assert_eq!(
        check(|p| p.errors = vec!["unknown token".into(), "second".into()]),
        Err(Rejection::Invalid("unknown token".into()))
    );
    assert_eq!(
        check(|p| p.required_sections.clear()),
        Err(Rejection::NoRequiredSections)
    );
    assert_eq!(
        check(|p| p.sections.retain(|s| s != "footer")),
        Err(Rejection::MissingSection("footer".into()))
    );
    assert_eq!(check(|p| p.contrast.clear()), Err(Rejection::NoContrast));
}

#[test]
fn every_pair_needs_the_minimum_contrast_and_a_real_ratio() {
    for ratio in [4.49, 0.0, 21.1, -5.0] {
        assert_eq!(
            check(|p| p.contrast[1].ratio = ratio),
            Err(Rejection::Contrast {
                pair: "link on background".into(),
                ratio,
            }),
            "{ratio}"
        );
    }
    // A minimum below 1 does not let a number that is no contrast ratio through.
    let mut p = good();
    p.contrast[0].ratio = 0.5;
    let lax = Structural { min_contrast: 0.0 };
    assert!(matches!(
        lax.check(&brief(false), &output(p.to_artifact().unwrap(), 1)),
        Err(Rejection::Contrast { .. })
    ));
    // A stricter minimum is applied.
    let strict = Structural { min_contrast: 7.0 };
    assert!(matches!(
        strict.check(&brief(false), &output(good().to_artifact().unwrap(), 1)),
        Err(Rejection::Contrast { .. })
    ));
}

#[test]
fn an_artifact_that_is_not_a_proposal_is_refused() {
    let mut other_version = good();
    other_version.proposal = sarathi_eval::structural::PROPOSAL_VERSION + 1;
    let mut version_zero = good();
    version_zero.proposal = 0;
    let mut not_finite = good();
    not_finite.contrast[0].ratio = f64::NAN;
    let mut unknown: serde_json::Value =
        serde_json::from_str(&good().to_artifact().unwrap()).unwrap();
    unknown["extra"] = serde_json::json!(1);
    for artifact in [
        "a theme".to_owned(),
        "{}".to_owned(),
        unknown.to_string(),
        other_version.to_artifact().unwrap(),
        version_zero.to_artifact().unwrap(),
        not_finite.to_artifact().unwrap(),
    ] {
        let r = Structural::default().check(&brief(false), &output(artifact.clone(), 1));
        assert!(matches!(r, Err(Rejection::Unreadable(_))), "{artifact}");
    }
}

fn no_change(reason: Option<&str>, total_ops: u32) -> HarnessOutput {
    let mut p = good();
    p.no_change_reason = reason.map(str::to_owned);
    HarnessOutput {
        artifact: p.to_artifact().unwrap_or_default(),
        valid_ops: 0,
        total_ops,
        ..HarnessOutput::default()
    }
}

#[test]
fn a_justified_no_change_passes_only_where_the_brief_allows_it() {
    let s = Structural::default();
    let why = Some("The headings are already serif and the body is sans.");
    assert_eq!(s.check(&brief(true), &no_change(why, 0)), Ok(()));
    assert_eq!(
        s.verdict(&brief(true), &no_change(why, 0)),
        AcceptanceVerdict::Accepted
    );
    // The brief does not allow it.
    assert_eq!(
        s.check(&brief(false), &no_change(why, 0)),
        Err(Rejection::NoValidOp)
    );
    // Every operation failed: the run tried to change something.
    assert_eq!(
        s.check(&brief(true), &no_change(why, 1)),
        Err(Rejection::NoValidOp)
    );
    // No reason, or a blank one.
    for reason in [None, Some(""), Some("  \n")] {
        assert_eq!(
            s.check(&brief(true), &no_change(reason, 0)),
            Err(Rejection::NoChangeUnexplained),
            "{reason:?}"
        );
    }
}

#[test]
fn a_no_change_still_meets_the_other_rules() {
    let mut p = good();
    p.no_change_reason = Some("nothing to do".into());
    p.contrast[0].ratio = 3.0;
    let out = HarnessOutput {
        artifact: p.to_artifact().unwrap(),
        ..HarnessOutput::default()
    };
    assert!(matches!(
        Structural::default().check(&brief(true), &out),
        Err(Rejection::Contrast { .. })
    ));
}

#[test]
fn a_version_1_proposal_is_read() {
    let mut v: serde_json::Value = serde_json::from_str(&good().to_artifact().unwrap()).unwrap();
    v["proposal"] = serde_json::json!(1);
    assert_eq!(
        Structural::default().check(&brief(false), &output(v.to_string(), 1)),
        Ok(())
    );
}

#[test]
fn a_version_1_proposal_with_a_no_change_reason_is_refused() {
    let mut p = good();
    p.proposal = 1;
    p.no_change_reason = Some("nothing to do".into());
    let out = HarnessOutput {
        artifact: p.to_artifact().unwrap(),
        ..HarnessOutput::default()
    };
    assert!(matches!(
        Structural::default().check(&brief(true), &out),
        Err(Rejection::Unreadable(_))
    ));
}

#[test]
fn a_version_3_proposal_with_a_no_change_kind_is_refused() {
    let mut p = good();
    p.proposal = 3;
    p.no_change_reason = Some("already warm".into());
    p.no_change_kind = Some(NoChangeKind::AlreadyMet);
    let out = HarnessOutput {
        artifact: p.to_artifact().unwrap(),
        ..HarnessOutput::default()
    };
    assert!(matches!(
        Structural::default().check(&brief(true), &out),
        Err(Rejection::Unreadable(_))
    ));
}

#[test]
fn the_acceptance_check_ignores_the_declared_no_change_kind() {
    // The brief, not the run, says whether no change is right: `already_met` on a brief that wants a change fails,
    // and any kind on a brief that allows no change passes.
    let mut p = good();
    p.proposal = 4;
    p.no_change_reason = Some("already warm".into());
    let s = Structural::default();
    for kind in [
        Some(NoChangeKind::AlreadyMet),
        Some(NoChangeKind::NeedsInput),
        Some(NoChangeKind::Declined),
        None,
    ] {
        p.no_change_kind = kind;
        let out = HarnessOutput {
            artifact: p.to_artifact().unwrap(),
            ..HarnessOutput::default()
        };
        assert_eq!(
            s.check(&brief(false), &out),
            Err(Rejection::NoValidOp),
            "{kind:?}"
        );
        assert_eq!(s.check(&brief(true), &out), Ok(()), "{kind:?}");
    }
}

#[test]
fn a_no_change_kind_is_written_in_snake_case() {
    let mut p = good();
    p.proposal = 4;
    p.no_change_kind = Some(NoChangeKind::AlreadyMet);
    let v: serde_json::Value = serde_json::from_str(&p.to_artifact().unwrap()).unwrap();
    assert_eq!(v["no_change_kind"], "already_met");
    for (text, kind) in [
        ("needs_input", NoChangeKind::NeedsInput),
        ("declined", NoChangeKind::Declined),
    ] {
        assert_eq!(
            serde_json::from_value::<NoChangeKind>(serde_json::json!(text)).unwrap(),
            kind
        );
    }
    assert!(serde_json::from_value::<NoChangeKind>(serde_json::json!("maybe")).is_err());
}

#[test]
fn the_site_check_judges_the_host_rules_alone() {
    let s = Structural::default();
    assert_eq!(s.check_site(&good()), Ok(()));
    let mut low = good();
    low.contrast[0].ratio = 3.1;
    assert_eq!(
        s.check_site(&low),
        Err(Rejection::Contrast {
            pair: "text on background".into(),
            ratio: 3.1
        })
    );
    let mut gone = good();
    gone.sections.retain(|x| x != "footer");
    assert_eq!(
        s.check_site(&gone),
        Err(Rejection::MissingSection("footer".into()))
    );
    let mut future = good();
    future.proposal = 99;
    assert!(matches!(
        s.check_site(&future),
        Err(Rejection::Unreadable(_))
    ));
    let mut early = good();
    early.proposal = 1;
    early.no_change_reason = Some("already".into());
    assert!(matches!(
        s.check_site(&early),
        Err(Rejection::Unreadable(_))
    ));
}

#[test]
fn the_site_check_never_reads_a_brief_rule_or_the_no_op_rules() {
    // The site check takes the proposal alone: no brief, so neither the no-op rules nor the brief's rules can apply.
    let mut p = good();
    p.proposal = 4;
    p.tokens = Some(serde_json::json!({"colors": {"primary": "#15803d"}}));
    assert_eq!(Structural::default().check_site(&p), Ok(()));
    // The same proposal under a brief whose rule fails: `check` refuses with the rule, `check_site` does not see it.
    let rule: sarathi_eval::expect::Expect = serde_json::from_value(
        serde_json::json!({"token": "/colors/primary", "equals": "#000000"}),
    )
    .unwrap();
    let mut b = brief(false);
    b.expect = vec![rule];
    let a = p.to_artifact().unwrap();
    assert!(matches!(
        Structural::default().check(&b, &output(a, 1)),
        Err(Rejection::Expectation { rule: 0, .. })
    ));
}

#[test]
fn a_run_that_changed_the_site_fails_a_no_change_kind_rule_whatever_it_declared() {
    // A needs-input brief: the right answer asks the person and leaves the site alone. A run that edits some other
    // property and still declares `needs_input` must fail, though its proposal alone looks like the right no-op.
    let mut b = brief(true);
    b.expect = vec![sarathi_eval::expect::Expect {
        no_change_kind: Some(NoChangeKind::NeedsInput),
        ..Default::default()
    }];
    let mut p = good();
    p.proposal = 4;
    p.no_change_reason = Some("which colour is your brand's?".into());
    p.no_change_kind = Some(NoChangeKind::NeedsInput);
    let s = Structural::default();
    let edited = HarnessOutput {
        artifact: p.to_artifact().unwrap(),
        valid_ops: 1,
        total_ops: 1,
        ..HarnessOutput::default()
    };
    assert!(
        matches!(s.check(&b, &edited), Err(Rejection::Expectation { rule: 0, why }) if why.contains("needs_input")),
        "{:?}",
        s.check(&b, &edited)
    );
    let no_op = HarnessOutput {
        artifact: p.to_artifact().unwrap(),
        ..HarnessOutput::default()
    };
    assert_eq!(s.check(&b, &no_op), Ok(()));
}
