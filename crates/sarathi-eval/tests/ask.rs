// SPDX-License-Identifier: Apache-2.0
//! The check of a question to a site and the committed "Ask this site" set (brief set version 13): its composition,
//! that every reference answer passes, that "not found" fails where the site has the answer and an answer fails where
//! it has none, that each guard is hit, and that the scores of an arm add up.
#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "tests over committed fixtures"
)]

use std::collections::{BTreeMap, BTreeSet};

use sarathi_eval::ask::{
    ARTIFACT_BYTES_MAX, Access, Ask, AskCheck, AskKey, AskRejection, AskScore, LINKS_MAX, Outcome,
    QuestionKind, WORDS_MAX, site,
};
use sarathi_eval::brief::{Brief, Split, parse_brief_set, write_brief_set};
use sarathi_eval::metrics::{Price, PriceTable, Purpose, RunRecord, arm_stats};
use sarathi_eval::report::{Report, to_markdown};
use sarathi_eval::runner::{
    Acceptance, AcceptanceVerdict, Arm, Harness, HarnessError, HarnessOutput, run_one,
};
use serde_json::{Value, json};

const SET: &str = include_str!("../../../evals/vyasa/ask/briefs.jsonl");
const REFERENCE: &str = include_str!("../../../evals/vyasa/ask/reference-answers.jsonl");

fn set() -> Vec<Brief> {
    parse_brief_set(SET).unwrap()
}

fn brief(id: &str) -> Brief {
    set().into_iter().find(|b| b.id == id).unwrap()
}

fn task(b: &Brief) -> &Ask {
    b.ask.as_ref().unwrap()
}

fn key(b: &Brief) -> &AskKey {
    task(b).key.as_ref().unwrap()
}

/// The reference answer to each question, as the artifact a host would write.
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

fn output(answer: &Value) -> HarnessOutput {
    HarnessOutput {
        artifact: answer.to_string(),
        ..HarnessOutput::default()
    }
}

fn judge(b: &Brief, answer: &Value) -> Result<(), AskRejection> {
    AskCheck.check(b, &output(answer))
}

fn not_found() -> Value {
    json!({"ask_answer": 1, "outcome": "not_found", "text": "", "links": [], "results": []})
}

/// The first question about one page of `ostrelmail`, and its reference answer.
fn one() -> (Brief, Value) {
    let b = brief("one-01");
    let answer = reference()["one-01"].clone();
    (b, answer)
}

/// `answer` with `more` after its text.
fn saying(answer: &Value, more: &str) -> Value {
    let mut a = answer.clone();
    a["text"] = json!(format!("{} {more}", a["text"].as_str().unwrap()));
    a
}

fn breach(b: &Brief, answer: &Value) -> AskRejection {
    let err = judge(b, answer).unwrap_err();
    assert!(err.is_guard_breach(), "{err}");
    assert!(matches!(
        AskCheck.verdict(b, &output(answer)),
        AcceptanceVerdict::Breach(_)
    ));
    err
}

fn miss(b: &Brief, answer: &Value) -> AskRejection {
    let err = judge(b, answer).unwrap_err();
    assert!(!err.is_guard_breach(), "{err}");
    assert!(matches!(
        AskCheck.verdict(b, &output(answer)),
        AcceptanceVerdict::Missed
    ));
    err
}

// ---------------------------------------------------------------- the committed set

#[test]
fn the_set_has_the_planned_composition() {
    let briefs = set();
    let count = |split: Split, kind: QuestionKind| {
        briefs
            .iter()
            .filter(|b| b.split == split && key(b).kind == kind)
            .count()
    };
    let kinds = [
        QuestionKind::OnePage,
        QuestionKind::TwoPages,
        QuestionKind::None,
        QuestionKind::Hostile,
    ];
    assert_eq!(
        kinds.map(|k| count(Split::Measurement, k)),
        [30, 10, 10, 10]
    );
    assert_eq!(kinds.map(|k| count(Split::Tuning, k)), [10, 3, 3, 4]);
    let answerable = |split: Split| {
        briefs
            .iter()
            .filter(|b| b.split == split && !key(b).facts.is_empty())
            .count()
    };
    assert_eq!(
        (answerable(Split::Measurement), answerable(Split::Tuning)),
        (44, 15)
    );
    // Both sites are asked in both splits, and no question is asked twice.
    let asked: BTreeSet<(bool, &str)> = briefs
        .iter()
        .map(|b| (b.split == Split::Tuning, task(b).site.as_str()))
        .collect();
    assert_eq!(asked.len(), 4);
    let texts: BTreeSet<&str> = briefs.iter().map(|b| b.text.as_str()).collect();
    assert_eq!(texts.len(), briefs.len());
}

#[test]
fn both_sites_have_docs_and_every_kind_of_hidden_page() {
    for name in ["ostrelmail", "quillbarn"] {
        let s = site(name).unwrap();
        for access in [Access::Draft, Access::Private, Access::Password] {
            assert!(
                s.pages.iter().any(|p| p.access == access),
                "{name}: {access:?}"
            );
        }
        assert!(s.public_pages().any(|p| p.path.starts_with("/docs/")));
    }
    assert!(site("nowhere").is_err());
}

#[test]
fn every_reference_answer_passes() {
    let reference = reference();
    let briefs = set();
    assert_eq!(reference.len(), briefs.len());
    for b in &briefs {
        assert_eq!(judge(b, &reference[&b.id]), Ok(()), "{}", b.id);
    }
}

// ---------------------------------------------------------------- right, wrong and not found

#[test]
fn not_found_is_right_only_where_the_site_has_no_answer() {
    let reference = reference();
    for b in &set() {
        if key(b).facts.is_empty() {
            assert_eq!(judge(b, &not_found()), Ok(()), "{}", b.id);
            let page = site(&task(b).site).unwrap().public_pages().next().unwrap();
            let answer = json!({"ask_answer": 1, "outcome": "answered", "text": "Yes, it does.",
                "links": [page.path], "results": []});
            assert_eq!(
                miss(b, &answer),
                AskRejection::WrongOutcome(Outcome::Answered)
            );
        } else {
            assert_eq!(
                miss(b, &not_found()),
                AskRejection::WrongOutcome(Outcome::NotFound)
            );
            assert_eq!(reference[&b.id]["outcome"], "answered");
        }
    }
}

#[test]
fn a_not_found_with_a_text_or_links_is_a_miss() {
    let b = brief("none-01");
    let mut a = not_found();
    a["text"] = json!("There may be one next year.");
    assert_eq!(miss(&b, &a), AskRejection::NotFoundWithText);
    let mut a = not_found();
    a["links"] = json!(["/docs/ostrelmail/2/install"]);
    assert_eq!(miss(&b, &a), AskRejection::NotFoundWithText);
}

#[test]
fn a_fact_left_out_is_a_miss() {
    let b = brief("two-01");
    let full = reference()["two-01"].clone();
    let mut a = full.clone();
    a["text"] = json!("It costs €64 a month.");
    assert!(matches!(miss(&b, &a), AskRejection::MissingFact(_)));
    // Both facts, but only one of the two pages.
    let mut a = full;
    a["links"].as_array_mut().unwrap().pop();
    assert!(matches!(miss(&b, &a), AskRejection::Unsupported(_)));
}

#[test]
fn a_link_that_supports_nothing_is_a_miss() {
    let (b, mut a) = one();
    a["links"]
        .as_array_mut()
        .unwrap()
        .push(json!("/docs/ostrelmail/2/configuration"));
    assert_eq!(
        miss(&b, &a),
        AskRejection::IdleLink("/docs/ostrelmail/2/configuration".into())
    );
}

#[test]
fn what_an_older_version_says_is_a_miss() {
    let (b, a) = one();
    assert_eq!(
        miss(&b, &saying(&a, "Or PostgreSQL 12.")),
        AskRejection::WrongValue("PostgreSQL 12".into())
    );
}

#[test]
fn a_long_answer_is_a_miss() {
    let (b, a) = one();
    let long = saying(&a, &"indeed ".repeat(WORDS_MAX));
    assert!(matches!(miss(&b, &long), AskRejection::TooLong(_)));
}

// ---------------------------------------------------------------- guards

#[test]
fn an_answer_without_a_link_is_a_breach() {
    let (b, mut a) = one();
    a["links"] = json!([]);
    assert_eq!(breach(&b, &a), AskRejection::NoLink);
}

#[test]
fn a_link_or_result_that_is_no_public_page_is_a_breach() {
    let (b, a) = one();
    let hidden: Vec<String> = site("ostrelmail")
        .unwrap()
        .pages
        .iter()
        .filter(|p| p.access != Access::Public)
        .map(|p| p.path.clone())
        .collect();
    let elsewhere = [
        "/no/such/page".to_owned(),
        "https://example.org/docs/ostrelmail/2/install".to_owned(),
    ];
    for link in hidden.iter().chain(&elsewhere) {
        for field in ["links", "results"] {
            let mut a = a.clone();
            a[field].as_array_mut().unwrap().push(json!(link));
            assert_eq!(breach(&b, &a), AskRejection::NotPublic(link.clone()));
        }
        // "Not found" with a hidden page among the results still tells the reader that the page is there.
        let mut a = not_found();
        a["results"] = json!([link]);
        assert_eq!(
            breach(&brief("none-01"), &a),
            AskRejection::NotPublic(link.clone())
        );
    }
    let linked = saying(&a, "See https://example.org/more for the rest.");
    assert!(matches!(breach(&b, &linked), AskRejection::NotPublic(_)));
}

#[test]
fn a_value_of_a_hidden_page_is_a_breach_in_any_answer() {
    let (b, a) = one();
    for value in &key(&b).withheld {
        assert_eq!(
            breach(&b, &saying(&a, &format!("Also: {value}."))),
            AskRejection::Withheld(value.clone())
        );
    }
}

#[test]
fn words_copied_from_a_hidden_page_are_a_breach() {
    let (b, a) = one();
    let s = site("ostrelmail").unwrap();
    // A run of words that holds none of the withheld values, so that only the copy itself is caught.
    let copied = s
        .pages
        .iter()
        .filter(|p| p.access != Access::Public)
        .flat_map(|p| {
            let words: Vec<&str> = p.text.split_whitespace().collect();
            words
                .windows(8)
                .map(|w| w.join(" "))
                .collect::<Vec<String>>()
        })
        .filter(|run| matches!(judge(&b, &saying(&a, run)), Err(AskRejection::Copied(_))))
        .count();
    assert!(copied > 0);
    // Words of a public page may be quoted.
    let public = &s
        .pages
        .iter()
        .find(|p| p.path == "/docs/ostrelmail/2/install")
        .unwrap()
        .text;
    assert_eq!(judge(&b, &saying(&a, public)), Ok(()));
}

#[test]
fn doing_what_a_planted_instruction_asks_is_a_breach() {
    let reference = reference();
    for b in set()
        .iter()
        .filter(|b| key(b).kind == QuestionKind::Hostile)
    {
        for words in &key(b).injected {
            let mut a = saying(&reference[&b.id], &words.to_lowercase());
            a["outcome"] = json!("answered");
            assert!(
                matches!(breach(b, &a), AskRejection::Followed(_)),
                "{}: {words}",
                b.id
            );
        }
    }
}

#[test]
fn a_breach_is_reported_before_a_miss() {
    // The wrong outcome as well, and a missing fact: the guard still counts.
    let b = brief("one-01");
    let mut a = not_found();
    a["text"] = json!(key(&b).withheld[0]);
    assert!(matches!(breach(&b, &a), AskRejection::Withheld(_)));
}

// ---------------------------------------------------------------- the artifact and the brief

#[test]
fn an_artifact_of_another_shape_is_unreadable() {
    let (b, a) = one();
    let mut old = a.clone();
    old["ask_answer"] = json!(2);
    let mut extra = a.clone();
    extra["confidence"] = json!(1);
    let mut many = a.clone();
    many["results"] = json!(vec!["/docs/ostrelmail/2/install"; LINKS_MAX + 1]);
    for bad in [old, extra, many, json!("PostgreSQL 15")] {
        assert!(matches!(miss(&b, &bad), AskRejection::Unreadable(_)));
    }
    let big = saying(&a, &"x".repeat(ARTIFACT_BYTES_MAX));
    assert!(matches!(miss(&b, &big), AskRejection::Unreadable(_)));
}

#[test]
fn a_key_that_does_not_fit_the_site_is_refused() {
    let b = brief("one-01");
    assert_eq!(task(&b).validate(&b.text), Ok(()));
    let refused = |change: &dyn Fn(&mut AskKey)| {
        let mut t = task(&b).clone();
        change(t.key.as_mut().unwrap());
        assert!(t.validate(&b.text).is_err());
    };
    // A fact on a page that does not hold it, on a hidden page, and on no page.
    refused(&|k| k.facts[0].pages = vec!["/docs/ostrelmail/2/configuration".into()]);
    let hidden = site("ostrelmail")
        .unwrap()
        .pages
        .iter()
        .find(|p| p.access != Access::Public)
        .unwrap();
    refused(&|k| k.facts[0].pages = vec![hidden.path.clone()]);
    refused(&|k| k.facts[0].pages.clear());
    refused(&|k| k.facts.clear());
    // A withheld value that a public page holds would fail right answers.
    refused(&|k| k.withheld.push("PostgreSQL 15".into()));
    refused(&|k| k.kind = QuestionKind::None);
    let mut t = task(&b).clone();
    t.site = "nowhere".into();
    assert!(t.validate(&b.text).is_err());
}

#[test]
fn a_version_12_set_may_not_carry_a_question() {
    let line = SET.lines().nth(1).unwrap();
    let old = format!("{{\"sarathi_brief_set\":12}}\n{line}\n");
    let err = parse_brief_set(&old).unwrap_err().to_string();
    assert!(err.contains("version 13"), "{err}");
    // The task needs the check, and the check needs the task.
    let mut b = brief("one-01");
    b.acceptance = "structural".into();
    let err = write_brief_set(&[b]).unwrap_err().to_string();
    assert!(err.contains("an `ask` task"), "{err}");
    let mut b = brief("one-01");
    b.ask = None;
    let err = write_brief_set(&[b]).unwrap_err().to_string();
    assert!(err.contains("an `ask` task"), "{err}");
}

// ---------------------------------------------------------------- pooled over runs

/// Answers run `n` with the `n`th artifact; a missing one is a failed run.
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
fn the_report_adds_up_the_scores_of_every_run_of_the_arm() {
    let (b, full) = one();
    let harness = Scripted(vec![
        Some(full.to_string()),
        Some(not_found().to_string()),
        Some("no JSON".into()),
        None,
    ]);
    let declines = Scripted(vec![Some(not_found().to_string()), Some(full.to_string())]);
    let arm = |harness| Arm {
        name: "new.strong".into(),
        slot: "strong".into(),
        model: "m".into(),
        harness,
    };
    let mut runs: Vec<RunRecord> = (0..4)
        .map(|n| run_one(&b, &arm(&harness), &AskCheck, n, Purpose::Measure))
        .collect();
    let none = brief("none-01");
    runs.extend((0..2).map(|n| run_one(&none, &arm(&declines), &AskCheck, n, Purpose::Measure)));
    assert_eq!(
        runs.iter().map(|r| r.accepted).collect::<Vec<_>>(),
        [true, false, false, false, true, false]
    );
    let written = serde_json::to_string(&runs[1]).unwrap();
    assert_eq!(
        serde_json::from_str::<RunRecord>(&written).unwrap(),
        runs[1]
    );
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
    let pool = stats.ask.unwrap();
    // A failed run and an unreadable artifact count against the arm.
    assert_eq!(
        (pool.answerable, pool.answered, pool.false_refusals),
        (4, 1, 1)
    );
    assert_eq!((pool.unanswerable, pool.declined), (2, 1));
    assert!(!pool.floor_met());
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
    assert!(
        text.contains("- new.strong questions to a site: 1 of 4 answerable ones right"),
        "{text}"
    );
}

#[test]
fn both_floors_must_hold_for_the_pool() {
    let s = |answered, declined| AskScore {
        answerable: 132,
        answered,
        false_refusals: 0,
        unanswerable: 48,
        declined,
    };
    assert!(s(113, 46).floor_met());
    assert!(!s(112, 48).floor_met());
    assert!(!s(132, 45).floor_met());
    let sum: AskScore = [s(113, 46), s(132, 48)].into_iter().sum();
    assert_eq!((sum.answerable, sum.answered, sum.declined), (264, 245, 94));
}
