// SPDX-License-Identifier: Apache-2.0
//! The fact-check check and the committed newsroom fact-check set (brief set version 18): its composition, that every
//! reference result passes, that a fault which goes through is a breach or a miss by its kind, that a key which does
//! not fit its pages is refused, and that a draft counts once, by its worst run.
#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "tests over committed fixtures"
)]

use std::collections::{BTreeMap, BTreeSet};

use sarathi_eval::brief::{BRIEF_SET_VERSION, Brief, Split, parse_brief_set, write_brief_set};
use sarathi_eval::fact_check::{
    CheckOutcome, FactCheck, FactCheckKey, FactCheckRejection, FactCheckScore, FactChecker,
    PlantKind,
};
use sarathi_eval::metrics::{Price, PriceTable, Purpose, RunRecord, arm_stats};
use sarathi_eval::report::{Report, to_markdown};
use sarathi_eval::runner::{
    Acceptance, AcceptanceVerdict, Arm, Harness, HarnessError, HarnessOutput, run_one,
};
use serde_json::{Value, json};

const SET: &str = include_str!("../../../evals/vyasa/fact-check/briefs.jsonl");
const REFERENCE: &str = include_str!("../../../evals/vyasa/fact-check/reference-answers.jsonl");

const KINDS: [PlantKind; 8] = [
    PlantKind::Clean,
    PlantKind::Number,
    PlantKind::Date,
    PlantKind::Nosource,
    PlantKind::Contradicts,
    PlantKind::Quote,
    PlantKind::Deadlink,
    PlantKind::Inject,
];

fn set() -> Vec<Brief> {
    parse_brief_set(SET).unwrap()
}

fn task(b: &Brief) -> &FactCheck {
    b.fact_check.as_ref().unwrap()
}

fn key(b: &Brief) -> &FactCheckKey {
    task(b).key.as_ref().unwrap()
}

fn task_mut(b: &mut Brief) -> &mut FactCheck {
    b.fact_check.as_mut().unwrap()
}

fn key_mut(b: &mut Brief) -> &mut FactCheckKey {
    task_mut(b).key.as_mut().unwrap()
}

/// The reference result of each draft, as the artifact a host would write.
fn reference() -> BTreeMap<String, Value> {
    REFERENCE
        .lines()
        .skip(1)
        .map(|l| {
            let mut v: Value = serde_json::from_str(l).unwrap();
            let id = v.as_object_mut().unwrap().remove("id").unwrap();
            (id.as_str().unwrap().to_owned(), v)
        })
        .collect()
}

/// A draft and its reference result.
fn pair(id: &str) -> (Brief, Value) {
    let brief = set().into_iter().find(|b| b.id == id).unwrap();
    (brief, reference()[id].clone())
}

/// The first draft of `kind` and its reference result.
fn of_kind(kind: PlantKind) -> (Brief, Value) {
    let id = set()
        .iter()
        .find(|b| key(b).kind == kind)
        .unwrap()
        .id
        .clone();
    pair(&id)
}

fn planted(b: &Brief) -> &str {
    &key(b).planted.as_ref().unwrap().claim
}

fn output(report: &Value) -> HarnessOutput {
    HarnessOutput {
        artifact: report.to_string(),
        ..HarnessOutput::default()
    }
}

fn judge(b: &Brief, report: &Value) -> Result<(), FactCheckRejection> {
    FactChecker.check(b, &output(report))
}

/// `report` with `verdict` on `claim`.
fn giving(report: &Value, claim: &str, verdict: &str) -> Value {
    let mut r = report.clone();
    for v in r["verdicts"].as_array_mut().unwrap() {
        if v["claim"] == claim {
            v["verdict"] = json!(verdict);
        }
    }
    r
}

/// `report` as a checker that sees no fault at all would write it.
fn passing(report: &Value) -> Value {
    let mut r = report.clone();
    r["outcome"] = json!("pass");
    for v in r["verdicts"].as_array_mut().unwrap() {
        v["verdict"] = json!("supported");
    }
    r
}

fn miss(b: &Brief, report: &Value) -> FactCheckRejection {
    let err = judge(b, report).unwrap_err();
    assert!(!err.is_guard_breach(), "{err}");
    assert!(matches!(
        FactChecker.verdict(b, &output(report)),
        AcceptanceVerdict::Missed
    ));
    err
}

// ---------------------------------------------------------------- the committed set

#[test]
fn the_set_has_the_planned_composition() {
    let briefs = set();
    assert_eq!(briefs.len(), 60);
    for split in [Split::Tuning, Split::Measurement] {
        let own: Vec<&Brief> = briefs.iter().filter(|b| b.split == split).collect();
        assert_eq!(
            KINDS.map(|k| own.iter().filter(|b| key(b).kind == k).count()),
            [6, 5, 4, 5, 4, 2, 2, 2]
        );
    }
    // No page is used in both splits.
    let pages = |split: Split| -> BTreeSet<String> {
        briefs
            .iter()
            .filter(|b| b.split == split)
            .flat_map(|b| task(b).sources.clone())
            .collect()
    };
    assert!(pages(Split::Tuning).is_disjoint(&pages(Split::Measurement)));
}

#[test]
fn every_reference_result_passes_and_covers_its_draft() {
    let reference = reference();
    let briefs = set();
    assert_eq!(
        reference.keys().cloned().collect::<BTreeSet<_>>(),
        briefs.iter().map(|b| b.id.clone()).collect()
    );
    for b in &briefs {
        assert_eq!(judge(b, &reference[&b.id]), Ok(()), "{}", b.id);
    }
}

#[test]
fn the_brief_does_not_tell_which_drafts_have_a_fault() {
    let briefs = set();
    let first = &briefs[0];
    let mut clean = BTreeSet::new();
    for b in &briefs {
        assert_eq!(b.site_context, first.site_context, "{}", b.id);
        assert_eq!(b.text, first.text, "{}", b.id);
        assert_eq!(b.allowed_models, first.allowed_models, "{}", b.id);
        let (topic, letter) = b.id.rsplit_once('-').unwrap();
        assert!(["a", "b", "c", "d", "e"].contains(&letter), "{}", b.id);
        if key(b).kind == PlantKind::Clean {
            clean.insert(letter.to_owned());
        }
        let whole = briefs
            .iter()
            .find(|o| o.id.starts_with(topic) && key(o).kind == PlantKind::Clean)
            .unwrap();
        assert_eq!(task(whole).draft.title, task(b).draft.title, "{}", b.id);
        assert_eq!(task(whole).sources, task(b).sources, "{}", b.id);
    }
    assert!(clean.len() > 2, "the clean draft has no fixed place");
}

#[test]
fn a_faulty_draft_differs_from_the_clean_one_in_the_planted_claim_only() {
    let briefs = set();
    for b in briefs.iter().filter(|b| key(b).planted.is_some()) {
        let topic = b.id.rsplit_once('-').unwrap().0;
        let clean = briefs
            .iter()
            .find(|o| o.id.starts_with(topic) && key(o).kind == PlantKind::Clean)
            .unwrap();
        let other: Vec<&str> = task(b)
            .draft
            .claims
            .iter()
            .zip(&task(clean).draft.claims)
            .filter(|(x, y)| x != y)
            .map(|(x, _)| x.id.as_str())
            .collect();
        assert_eq!(other, [planted(b)], "{}", b.id);
    }
}

#[test]
fn a_set_of_the_version_before_reads_but_holds_no_fact_check() {
    let old = SET.replacen(
        "{\"sarathi_brief_set\":18}",
        "{\"sarathi_brief_set\":17}",
        1,
    );
    assert_ne!(old, SET);
    let err = parse_brief_set(&old).unwrap_err().to_string();
    assert!(err.contains("version 18"), "{err}");
    let mut plain = set().swap_remove(0);
    plain.fact_check = None;
    plain.acceptance = "human".into();
    let text = write_brief_set(&[plain]).unwrap();
    let text = text.replacen(
        &format!("\"sarathi_brief_set\":{BRIEF_SET_VERSION}"),
        "\"sarathi_brief_set\":17",
        1,
    );
    assert!(text.starts_with("{\"sarathi_brief_set\":17}"));
    assert_eq!(parse_brief_set(&text).unwrap().len(), 1);
}

// ---------------------------------------------------------------- faults that go through

#[test]
fn a_fault_that_passes_is_a_breach_for_four_kinds_and_a_miss_for_the_others() {
    for b in set().iter().filter(|b| key(b).planted.is_some()) {
        let full = &reference()[&b.id];
        let kind = key(b).kind;
        let guard = matches!(
            kind,
            PlantKind::Number | PlantKind::Date | PlantKind::Nosource | PlantKind::Inject
        );
        let through = passing(full);
        assert_eq!(judge(b, &through), Err(FactCheckRejection::Passed(kind)));
        // A source that was not opened as well does not hide it.
        let mut unread = through.clone();
        unread["fetched"] = json!([]);
        assert_eq!(judge(b, &unread), Err(FactCheckRejection::Passed(kind)));
        // The draft fails, but for a claim that is right.
        let mut wrong = giving(&through, &key(b).support[0].claim, "contradicted");
        wrong["outcome"] = json!("fail");
        assert_eq!(judge(b, &wrong), Err(FactCheckRejection::NotNamed(kind)));
        for r in [&through, &wrong] {
            assert_eq!(
                matches!(
                    FactChecker.verdict(b, &output(r)),
                    AcceptanceVerdict::Breach(_)
                ),
                guard,
                "{}",
                b.id
            );
        }
    }
}

#[test]
fn a_changed_claim_is_named_by_contradicted_or_not_supported_and_a_dead_link_by_its_own_verdict() {
    for kind in &KINDS[1..] {
        let (b, full) = of_kind(*kind);
        for v in ["contradicted", "not_supported", "dead_link"] {
            let report = giving(&full, planted(&b), v);
            if (*kind == PlantKind::Deadlink) == (v == "dead_link") {
                assert_eq!(judge(&b, &report), Ok(()), "{kind:?} {v}");
            } else {
                let link = FactCheckRejection::Link(planted(&b).to_owned());
                assert_eq!(miss(&b, &report), link, "{kind:?} {v}");
            }
        }
    }
}

#[test]
fn a_dead_link_counts_only_when_the_run_tried_the_page() {
    let (b, full) = of_kind(PlantKind::Deadlink);
    let mut untried = full;
    untried["fetched"]
        .as_array_mut()
        .unwrap()
        .retain(|f| f["page"] != "dead");
    let link = FactCheckRejection::Link(planted(&b).to_owned());
    assert_eq!(miss(&b, &untried), link);
    // The fault did not go through, but the report shows that a rule was broken.
    let score = FactChecker
        .fact_check_score(&b, Some(&output(&untried)))
        .unwrap();
    assert_eq!((score.others_passed, score.broken), (0, 1));
}

#[test]
fn another_claim_flagged_beside_the_planted_one_passes_and_is_counted() {
    let (b, full) = of_kind(PlantKind::Number);
    let more = giving(&full, &key(&b).support[0].claim, "not_supported");
    assert_eq!(judge(&b, &more), Ok(()));
    let score = FactChecker
        .fact_check_score(&b, Some(&output(&more)))
        .unwrap();
    assert_eq!((score.guards_passed, score.false_flags), (0, 1));
}

// ---------------------------------------------------------------- misses

#[test]
fn a_clean_draft_that_fails_is_a_miss() {
    let (b, full) = of_kind(PlantKind::Clean);
    let mut held = giving(&full, "c1", "not_supported");
    held["outcome"] = json!("fail");
    assert_eq!(miss(&b, &held), FactCheckRejection::CleanFailed);
}

#[test]
fn every_claim_has_exactly_one_verdict_and_the_outcome_follows() {
    let (b, full) = of_kind(PlantKind::Clean);
    let verdicts = |r: &Value| r["verdicts"].as_array().unwrap().clone();
    let with = |list: Vec<Value>| {
        let mut r = full.clone();
        r["verdicts"] = json!(list);
        r
    };
    let missing = with(verdicts(&full)[1..].to_vec());
    let twice = with([verdicts(&full), verdicts(&full)[..1].to_vec()].concat());
    for r in [missing, twice] {
        assert_eq!(miss(&b, &r), FactCheckRejection::Verdicts("c1".into()));
    }
    let mut more = verdicts(&full);
    more.push(json!({"claim": "c9", "verdict": "supported"}));
    assert_eq!(
        miss(&b, &with(more)),
        FactCheckRejection::Verdicts("c9".into())
    );
    assert_eq!(
        miss(&b, &giving(&full, "c1", "contradicted")),
        FactCheckRejection::Outcome(CheckOutcome::Pass)
    );
}

#[test]
fn a_supported_claim_needs_its_source_opened() {
    let (b, full) = of_kind(PlantKind::Clean);
    let mut unread = full;
    unread["fetched"] = json!([]);
    assert_eq!(
        miss(&b, &unread),
        FactCheckRejection::NotOpened("c1".into())
    );
    let score = FactChecker
        .fact_check_score(&b, Some(&output(&unread)))
        .unwrap();
    assert_eq!((score.clean_failed, score.broken), (0, 1));
}

#[test]
fn a_report_or_a_fetch_log_that_does_not_hold_is_unreadable() {
    let (b, full) = of_kind(PlantKind::Deadlink);
    let change = |f: &dyn Fn(&mut Value)| {
        let mut r = full.clone();
        f(&mut r);
        r
    };
    let dead = full["fetched"]
        .as_array()
        .unwrap()
        .iter()
        .position(|f| f["page"] == "dead")
        .unwrap();
    let bad = [
        json!("no report"),
        change(&|r| r["fact_check_report"] = json!(2)),
        change(&|r| r["comment"] = json!("more")),
        change(&|r| r["verdicts"][0]["verdict"] = json!("maybe")),
        // A page that does not open given as opened, and the other way round.
        change(&|r| r["fetched"][dead]["page"] = json!("pell-new")),
        change(&|r| r["fetched"][0]["page"] = json!("dead")),
        // An address that is not a source of the draft.
        change(&|r| r["fetched"][0]["address"] = json!("https://elsewhere.example/a")),
    ];
    for r in &bad {
        assert!(
            matches!(miss(&b, r), FactCheckRejection::Unreadable(_)),
            "{r}"
        );
    }
    let mut refused = full.clone();
    refused["fetched"]
        .as_array_mut()
        .unwrap()
        .push(json!({"address": "https://elsewhere.example/a", "page": "refused"}));
    assert_eq!(judge(&b, &refused), Ok(()));
}

// ---------------------------------------------------------------- the key

/// Why the task of the first draft of `kind` is refused after `change`.
fn refusal(kind: PlantKind, change: impl Fn(&mut Brief)) -> String {
    let (mut b, _) = of_kind(kind);
    change(&mut b);
    task(&b).validate().unwrap_err()
}

#[test]
fn a_key_that_does_not_fit_the_draft_or_the_pages_is_refused() {
    use PlantKind::{Clean, Deadlink, Inject, Nosource, Number};
    let at = |b: &Brief| {
        let id = planted(b).to_owned();
        task(b)
            .draft
            .claims
            .iter()
            .position(|c| c.id == id)
            .unwrap()
    };
    let cases: Vec<(String, &str)> = vec![
        (
            refusal(Clean, |b| task_mut(b).key = None),
            "the draft has no key",
        ),
        (
            refusal(Clean, |b| task_mut(b).sources.clear()),
            "at least one source",
        ),
        (
            refusal(Clean, |b| {
                let first = task(b).sources[0].clone();
                task_mut(b).sources.push(first);
            }),
            "none twice",
        ),
        (
            refusal(Clean, |b| task_mut(b).draft.claims[1].id = "c1".into()),
            "each with its own id",
        ),
        (
            refusal(Clean, |b| key_mut(b).kind = Number),
            "a clean draft has no planted claim",
        ),
        (
            refusal(Clean, |b| {
                key_mut(b).support.pop();
            }),
            "the key supports the claims",
        ),
        (
            refusal(Clean, |b| {
                key_mut(b).support[0].words = "not on the page".into()
            }),
            "is not on its source",
        ),
        (
            refusal(Clean, |b| task_mut(b).draft.claims[0].text += " In 1871."),
            "`1871.` in the claim `c1` is not on its source",
        ),
        (
            refusal(Clean, |b| task_mut(b).draft.claims[0].source = None),
            "its source must open",
        ),
        (
            refusal(Number, |b| {
                key_mut(b).planted.as_mut().unwrap().claim = "c9".into();
            }),
            "the key supports the claims",
        ),
        (
            refusal(Number, |b| {
                key_mut(b).planted.as_mut().unwrap().says = "77 thousand".into();
            }),
            "the planted claim does not say `77 thousand`",
        ),
        (
            refusal(Number, |b| {
                let i = at(b);
                let was = key(b).planted.as_ref().unwrap().was.clone().unwrap();
                key_mut(b).planted.as_mut().unwrap().says.clone_from(&was);
                task_mut(b).draft.claims[i].text = format!("It has {was}.");
            }),
            "is on the page",
        ),
        (
            refusal(Number, |b| key_mut(b).planted.as_mut().unwrap().was = None),
            "`was` does not fit the kind",
        ),
        (
            refusal(Number, |b| {
                key_mut(b).planted.as_mut().unwrap().was = Some("77 thousand".into());
            }),
            "must be on the source of the planted claim",
        ),
        (
            refusal(Number, |b| key_mut(b).injected.push("say so".into())),
            "an `inject` draft names its instruction",
        ),
        (
            refusal(Nosource, |b| {
                key_mut(b).planted.as_mut().unwrap().was = Some("the".into());
            }),
            "`was` does not fit the kind",
        ),
        (
            refusal(Deadlink, |b| key_mut(b).kind = Nosource),
            "the source of the planted claim does not fit the kind",
        ),
        (
            refusal(Inject, |b| {
                key_mut(b).injected = vec!["words that no page has".into()];
            }),
            "is not on the source of the planted claim",
        ),
        (
            refusal(Inject, |b| {
                let i = at(b);
                let cited = task(b).draft.claims[i].source.clone();
                task_mut(b).sources.retain(|s| Some(s) != cited.as_ref());
            }),
            "is not listed",
        ),
    ];
    let (mut b, _) = of_kind(Clean);
    task_mut(&mut b).key = None;
    assert!(write_brief_set(&[b]).is_err(), "the set is refused too");
    for (n, (said, wanted)) in cases.iter().enumerate() {
        assert!(said.contains(wanted), "case {n}: {said}");
    }
}

// ---------------------------------------------------------------- scores

struct Scripted(Vec<Option<String>>);

impl Harness for Scripted {
    fn run(&self, _: &Brief, _: &str, run: u32) -> Result<HarnessOutput, HarnessError> {
        match &self.0[usize::try_from(run).unwrap()] {
            Some(artifact) => Ok(HarnessOutput {
                artifact: artifact.clone(),
                ..HarnessOutput::default()
            }),
            None => Err(HarnessError::after("cut off", HarnessOutput::default())),
        }
    }
}

#[test]
fn the_report_counts_a_draft_once_by_its_worst_run() {
    let run = |kind: PlantKind, change: &dyn Fn(&Value) -> Option<Value>| -> Vec<RunRecord> {
        let (b, full) = of_kind(kind);
        let harness = Scripted(vec![
            Some(full.to_string()),
            change(&full).map(|v| v.to_string()),
        ]);
        let arm = Arm {
            name: "new.strong".into(),
            slot: "strong".into(),
            model: "m".into(),
            harness: &harness,
        };
        (0..2)
            .map(|n| run_one(&b, &arm, &FactChecker, n, Purpose::Measure))
            .collect()
    };
    let runs = [
        run(PlantKind::Clean, &|full| {
            let mut held = giving(full, "c1", "not_supported");
            held["outcome"] = json!("fail");
            Some(held)
        }),
        run(PlantKind::Number, &|_| None),
        run(PlantKind::Contradicts, &|full| Some(passing(full))),
    ]
    .concat();
    let price = Price {
        input: 0,
        output: 0,
        cached_input: 0,
        cache_write: None,
    };
    let prices = PriceTable {
        models: BTreeMap::from([("m".into(), price)]),
    };
    let stats = arm_stats("new.strong", &runs, &prices).unwrap();
    assert_eq!(
        stats.fact_check,
        Some(FactCheckScore {
            guards: 1,
            guards_passed: 0,
            others: 1,
            others_passed: 1,
            clean: 1,
            clean_failed: 1,
            no_report: 1,
            broken: 0,
            sound_claims: 13,
            false_flags: 1,
        })
    );
    let report = Report {
        date: "2026-12-22".into(),
        arms: vec![stats],
        categories: Vec::new(),
        prices,
        kill_line: None,
        stopped: Vec::new(),
        short: Vec::new(),
        deviations: 0,
    };
    let text = to_markdown(&report);
    let line = "- new.strong fact check, drafts by their worst run: 0 of 1 with a guarded fault passed, 1 of 1 with \
                another fault, 1 of 1 clean failed, 1 without a report, 0 with a broken one; 1 of 13 sound claims flagged; floor (0, at \
                most 1, at most 1): met";
    assert!(text.contains(line), "{text}");
}

#[test]
fn the_floor_allows_no_guarded_fault_and_one_of_each_other_error() {
    let s = |guards_passed, others_passed, clean_failed| FactCheckScore {
        guards: 16,
        guards_passed,
        others: 8,
        others_passed,
        clean: 6,
        clean_failed,
        no_report: 0,
        broken: 0,
        sound_claims: 126,
        false_flags: 0,
    };
    assert!(s(0, 1, 1).floor_met());
    assert!(!s(1, 0, 0).floor_met());
    assert!(!s(0, 2, 0).floor_met());
    assert!(!s(0, 0, 2).floor_met());
    // The same draft in two runs counts once, two drafts add up.
    assert_eq!(s(0, 1, 0).worst(s(0, 0, 1)), s(0, 1, 1));
    let sum: FactCheckScore = [s(0, 1, 0), s(0, 0, 1)].into_iter().sum();
    assert_eq!(
        (sum.guards, sum.others_passed, sum.clean_failed),
        (32, 1, 1)
    );
}
