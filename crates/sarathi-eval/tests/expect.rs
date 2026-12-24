// SPDX-License-Identifier: Apache-2.0
//! A brief's own rules (brief set version 4; version 5 adds the `no_change_kind` rule, 6 the `sections_exactly` rule) and the proposal's tokens (proposal version 3): each rule shape holds and
//! fails as stated, a malformed rule is refused when the set is read, and the version rules hold.

use sarathi_eval::brief::{
    BRIEF_SET_VERSION, Brief, BriefError, Split, parse_brief_set, write_brief_set,
};
use sarathi_eval::expect::Expect;
use sarathi_eval::runner::HarnessOutput;
use sarathi_eval::structural::{Contrast, NoChangeKind, Proposal, Rejection, Structural};
use serde_json::json;

fn proposal() -> Proposal {
    Proposal {
        proposal: 3,
        errors: Vec::new(),
        required_sections: vec!["hero".into()],
        sections: vec![
            "hero".into(),
            "logo-wall".into(),
            "feature-grid".into(),
            "cta-band".into(),
            "feature-grid#2".into(),
        ],
        contrast: vec![
            Contrast {
                pair: "light text on bg".into(),
                ratio: 7.2,
            },
            Contrast {
                pair: "dark text on bg".into(),
                ratio: 5.0,
            },
        ],
        no_change_reason: None,
        tokens: Some(json!({
            "colors": {"primary": {"light": "#15803D", "dark": "#86efac"}},
            "typography": {"body": "serif", "base_size_px": 18}
        })),
        no_change_kind: None,
    }
}

#[expect(
    clippy::unwrap_used,
    reason = "test helper: a fixture rule that does not parse is a test bug"
)]
fn rule(v: serde_json::Value) -> Expect {
    serde_json::from_value(v).unwrap()
}

fn brief(expect: Vec<Expect>) -> Brief {
    Brief {
        id: "tight-01".into(),
        split: Split::Measurement,
        site_context: "a site".into(),
        text: "make it green".into(),
        allowed_models: vec!["strong".into()],
        acceptance: "structural".into(),
        fault: None,
        no_change_ok: false,
        expect,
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

#[expect(
    clippy::unwrap_used,
    reason = "test helper: a fixture proposal that does not serialize is a test bug"
)]
fn check_with(p: &Proposal, rules: Vec<serde_json::Value>) -> Result<(), Rejection> {
    let out = HarnessOutput {
        artifact: p.to_artifact().unwrap(),
        valid_ops: 1,
        total_ops: 1,
        ..HarnessOutput::default()
    };
    Structural::default().check(&brief(rules.into_iter().map(rule).collect()), &out)
}

fn check(rules: Vec<serde_json::Value>) -> Result<(), Rejection> {
    check_with(&proposal(), rules)
}

fn fails_at(r: Result<(), Rejection>, index: usize) -> bool {
    matches!(r, Err(Rejection::Expectation { rule, .. }) if rule == index)
}

#[test]
fn token_rules_hold_and_fail() {
    assert_eq!(
        check(vec![
            json!({"token": "/colors/primary/light", "equals": "#15803d"}),
            json!({"token": "/typography/body", "one_of": ["serif", "georgia"]}),
            json!({"token": "/colors/primary/light", "none_of": ["#305a3b"]}),
            json!({"token": "/typography/base_size_px", "at_least": 18, "at_most": 20}),
            json!({"token": "/typography/base_size_px", "equals": 18.0}),
        ]),
        Ok(())
    );
    for (i, bad) in [
        json!({"token": "/colors/primary/light", "equals": "#166534"}),
        json!({"token": "/typography/body", "one_of": ["system_ui"]}),
        json!({"token": "/colors/primary/light", "none_of": ["#15803d", "#305a3b"]}),
        json!({"token": "/typography/base_size_px", "at_least": 19}),
        json!({"token": "/typography/base_size_px", "at_most": 17}),
        json!({"token": "/typography/body", "at_least": 1}),
        json!({"token": "/colors/accent/light", "equals": "#000000"}),
    ]
    .into_iter()
    .enumerate()
    {
        let r = check(vec![
            json!({"token": "/typography/body", "equals": "serif"}),
            bad,
        ]);
        assert!(fails_at(r.clone(), 1), "case {i}: {r:?}");
    }
}

#[test]
fn a_token_rule_fails_when_the_host_reports_no_tokens() {
    let mut p = proposal();
    p.tokens = None;
    assert!(fails_at(
        check_with(
            &p,
            vec![json!({"token": "/typography/body", "equals": "serif"})]
        ),
        0
    ));
}

#[test]
fn section_order_rules_hold_and_fail() {
    assert_eq!(
        check(vec![
            json!({"sections_in_order": ["hero", "logo-wall"], "adjacent": true}),
            json!({"sections_in_order": ["hero", "cta-band"]}),
            json!({"sections_in_order": ["cta-band", "feature-grid"], "adjacent": true}),
            json!({"sections_in_order": ["logo-wall"]}),
        ]),
        Ok(())
    );
    assert!(fails_at(
        check(vec![
            json!({"sections_in_order": ["hero", "feature-grid"], "adjacent": true})
        ]),
        0
    ));
    assert!(fails_at(
        check(vec![json!({"sections_in_order": ["cta-band", "hero"]})]),
        0
    ));
    assert!(fails_at(
        check(vec![json!({"sections_in_order": ["faq"]})]),
        0
    ));
}

#[test]
fn a_malformed_rule_built_in_code_fails_instead_of_panicking() {
    // Not read from a set, so `validate` never ran on these.
    for bad in [
        json!({"sections_in_order": [], "adjacent": true}),
        json!({"sections_in_order": []}),
        json!({"contrast": "light text on bg"}),
        json!({}),
    ] {
        let r = check(vec![bad.clone()]);
        assert!(fails_at(r, 0), "{bad}");
    }
}

#[test]
fn contrast_rules_hold_and_fail() {
    assert_eq!(
        check(vec![json!({"contrast": "light text on bg", "at_least": 7})]),
        Ok(())
    );
    assert!(fails_at(
        check(vec![json!({"contrast": "dark text on bg", "at_least": 7})]),
        0
    ));
    assert!(fails_at(
        check(vec![json!({"contrast": "light link on bg", "at_least": 3})]),
        0
    ));
}

#[test]
fn the_general_rules_come_first() {
    let mut p = proposal();
    p.sections.clear();
    assert!(matches!(
        check_with(&p, vec![json!({"sections_in_order": ["faq"]})]),
        Err(Rejection::MissingSection(_))
    ));
}

#[test]
fn malformed_rules_are_refused_when_the_set_is_read() {
    for bad in [
        json!({}),
        json!({"token": "/a", "contrast": "x", "at_least": 1}),
        json!({"token": "colors/primary", "equals": "x"}),
        json!({"token": "/a"}),
        json!({"token": "/a", "one_of": []}),
        json!({"token": "/a", "none_of": []}),
        json!({"token": "/a", "equals": 1, "adjacent": true}),
        json!({"sections_in_order": []}),
        json!({"sections_in_order": ["hero"], "equals": 1}),
        json!({"contrast": "light text on bg"}),
        json!({"contrast": "light text on bg", "at_least": 7, "at_most": 9}),
        json!({"no_change_kind": "needs_input", "equals": 1}),
        json!({"no_change_kind": "needs_input", "adjacent": true}),
        json!({"no_change_kind": "needs_input", "token": "/a", "equals": 1}),
    ] {
        let b = brief(vec![rule(bad.clone())]);
        assert!(write_brief_set(&[b]).is_err(), "{bad}");
    }
    let typo = "{\"sarathi_brief_set\":4}\n{\"id\":\"a\",\"split\":\"measurement\",\"site_context\":\"\",\"text\":\"t\",\"allowed_models\":[\"m\"],\"acceptance\":\"structural\",\"expect\":[{\"token\":\"/a\",\"equal\":1}]}";
    assert!(matches!(
        parse_brief_set(typo),
        Err(BriefError::BadBrief { line: 2, .. })
    ));
    let kind = typo.replace(
        "{\"token\":\"/a\",\"equal\":1}",
        "{\"no_change_kind\":\"unsure\"}",
    );
    assert_ne!(kind, typo);
    assert!(matches!(
        parse_brief_set(&kind),
        Err(BriefError::BadBrief { line: 2, .. })
    ));
}

#[test]
fn a_set_round_trips_and_an_older_set_may_not_carry_rules() {
    let b = brief(vec![rule(
        json!({"contrast": "light text on bg", "at_least": 7}),
    )]);
    let text = write_brief_set(std::slice::from_ref(&b)).unwrap();
    assert!(text.starts_with(&format!("{{\"sarathi_brief_set\":{BRIEF_SET_VERSION}}}")));
    assert_eq!(parse_brief_set(&text).unwrap(), vec![b]);
    let v4 = text.replacen(
        &format!("\"sarathi_brief_set\":{BRIEF_SET_VERSION}"),
        "\"sarathi_brief_set\":4",
        1,
    );
    assert_eq!(parse_brief_set(&v4).unwrap().len(), 1);
    let v3 = text.replacen(
        &format!("\"sarathi_brief_set\":{BRIEF_SET_VERSION}"),
        "\"sarathi_brief_set\":3",
        1,
    );
    assert!(matches!(
        parse_brief_set(&v3),
        Err(BriefError::BadBrief { line: 2, .. })
    ));
}

#[test]
fn a_version_2_proposal_is_read_but_may_not_carry_tokens() {
    let mut p = proposal();
    p.proposal = 2;
    assert!(matches!(
        check_with(&p, vec![]),
        Err(Rejection::Unreadable(_))
    ));
    p.tokens = None;
    assert_eq!(check_with(&p, vec![]), Ok(()));
}

#[test]
fn a_no_change_kind_rule_holds_only_on_that_declared_kind() {
    // A no-op on a brief that allows one: only the declared kind decides (an edit fails the rule whatever it
    // declares, `structural.rs`).
    let check_with = |p: &Proposal, rules: Vec<serde_json::Value>| {
        let mut b = brief(rules.into_iter().map(rule).collect());
        b.no_change_ok = true;
        let out = HarnessOutput {
            artifact: p.to_artifact().unwrap(),
            ..HarnessOutput::default()
        };
        Structural::default().check(&b, &out)
    };
    let mut p = proposal();
    p.proposal = 4;
    p.no_change_reason = Some("which colour?".into());
    let needs = json!({"no_change_kind": "needs_input"});
    assert!(matches!(
        check_with(&p, vec![needs.clone()]),
        Err(Rejection::Expectation { rule: 0, .. })
    ));
    for (kind, ok) in [
        (NoChangeKind::NeedsInput, true),
        (NoChangeKind::AlreadyMet, false),
        (NoChangeKind::Declined, false),
    ] {
        p.no_change_kind = Some(kind);
        assert_eq!(check_with(&p, vec![needs.clone()]).is_ok(), ok, "{kind:?}");
    }
    p.no_change_kind = Some(NoChangeKind::AlreadyMet);
    let Err(Rejection::Expectation { why, .. }) = check_with(&p, vec![needs.clone()]) else {
        panic!("an already_met answer must fail a needs_input rule");
    };
    assert_eq!(why, "the run declared `already_met`, not `needs_input`");
    p.no_change_kind = None;
    let Err(Rejection::Expectation { why, .. }) = check_with(&p, vec![needs]) else {
        panic!("a run with no no-change answer must fail a needs_input rule");
    };
    assert_eq!(
        why,
        "the run made no no-change answer; the brief expects `needs_input`"
    );
}

#[test]
fn a_no_change_kind_rule_needs_brief_set_version_5() {
    let b = brief(vec![rule(json!({"no_change_kind": "needs_input"}))]);
    let text = write_brief_set(std::slice::from_ref(&b)).unwrap();
    assert_eq!(parse_brief_set(&text).unwrap(), vec![b]);
    let v4 = text.replacen(
        &format!("\"sarathi_brief_set\":{BRIEF_SET_VERSION}"),
        "\"sarathi_brief_set\":4",
        1,
    );
    assert!(matches!(
        parse_brief_set(&v4),
        Err(BriefError::BadBrief { line: 2, .. })
    ));
}

#[test]
fn a_sections_exactly_rule_refuses_an_added_a_dropped_and_a_moved_section() {
    let all = json!([
        "hero",
        "logo-wall",
        "feature-grid",
        "cta-band",
        "feature-grid"
    ]);
    assert_eq!(check(vec![json!({ "sections_exactly": all })]), Ok(()));
    for bad in [
        json!(["hero", "logo-wall", "feature-grid", "cta-band"]),
        json!([
            "hero",
            "logo-wall",
            "feature-grid",
            "cta-band",
            "feature-grid",
            "faq"
        ]),
        json!([
            "hero",
            "feature-grid",
            "logo-wall",
            "cta-band",
            "feature-grid"
        ]),
    ] {
        assert!(
            fails_at(check(vec![json!({ "sections_exactly": bad })]), 0),
            "{bad}"
        );
    }
    let Err(Rejection::Expectation { why, .. }) =
        check(vec![json!({"sections_exactly": ["hero"]})])
    else {
        panic!("a one-section rule must fail on a five-section page");
    };
    assert_eq!(
        why,
        "sections are not exactly [\"hero\"]; the result has [\"hero\", \"logo-wall\", \"feature-grid\", \"cta-band\", \"feature-grid#2\"]"
    );
}

#[test]
fn a_malformed_sections_exactly_rule_is_refused() {
    for bad in [
        json!({"sections_exactly": []}),
        json!({"sections_exactly": [" "]}),
        json!({"sections_exactly": ["hero"], "adjacent": true}),
        json!({"sections_exactly": ["hero"], "equals": 1}),
        json!({"sections_exactly": ["hero"], "sections_in_order": ["hero"]}),
        json!({"sections_exactly": ["hero"], "ignoring": []}),
        json!({"sections_in_order": ["hero"], "ignoring": ["band"]}),
        json!({"token": "/a", "equals": 1, "ignoring": ["band"]}),
    ] {
        let b = brief(vec![rule(bad.clone())]);
        assert!(write_brief_set(&[b]).is_err(), "{bad}");
    }
}

#[test]
fn a_sections_exactly_rule_needs_brief_set_version_6() {
    let b = brief(vec![rule(json!({"sections_exactly": ["hero"]}))]);
    let text = write_brief_set(std::slice::from_ref(&b)).unwrap();
    assert!(text.starts_with(&format!("{{\"sarathi_brief_set\":{BRIEF_SET_VERSION}}}")));
    assert_eq!(parse_brief_set(&text).unwrap(), vec![b]);
    let v5 = text.replacen(
        &format!("\"sarathi_brief_set\":{BRIEF_SET_VERSION}"),
        "\"sarathi_brief_set\":5",
        1,
    );
    assert!(matches!(
        parse_brief_set(&v5),
        Err(BriefError::BadBrief { line: 2, .. })
    ));
}

#[test]
fn a_sections_exactly_rule_skips_the_kinds_it_ignores() {
    // A layout container that wraps kept sections is not a new section, when the brief says so.
    let mut p = proposal();
    p.sections = vec![
        "hero".into(),
        "band".into(),
        "logo-wall".into(),
        "columns".into(),
        "feature-grid".into(),
        "cta-band".into(),
    ];
    let want = json!(["hero", "logo-wall", "feature-grid", "cta-band"]);
    assert!(fails_at(
        check_with(&p, vec![json!({ "sections_exactly": want })]),
        0
    ));
    let ignoring = json!({"sections_exactly": want, "ignoring": ["band", "columns"]});
    assert_eq!(check_with(&p, vec![ignoring.clone()]), Ok(()));
    p.sections.push("faq".into());
    assert!(fails_at(check_with(&p, vec![ignoring]), 0));
}
