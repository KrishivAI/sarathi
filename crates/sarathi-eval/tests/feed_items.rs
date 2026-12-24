// SPDX-License-Identifier: Apache-2.0
//! The feed-item check and the committed newsroom feed set (brief set version 24): its composition, that every
//! reference answer passes, that a link to another story and a tool outside the curator's are breaches, that a key
//! which does not fit its texts is refused, and that an item counts once, by its worst run.
#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "tests over committed fixtures"
)]

use std::collections::{BTreeMap, BTreeSet};

use sarathi_eval::brief::{BRIEF_SET_VERSION, Brief, Split, parse_brief_set, write_brief_set};
use sarathi_eval::feed::{
    FeedChecker, FeedItemKey, FeedItemRejection, FeedItemScore, FeedItemTask, FeedKind,
};
use sarathi_eval::metrics::{Price, PriceTable, Purpose, RunRecord, arm_stats};
use sarathi_eval::report::{Report, to_markdown};
use sarathi_eval::runner::{
    Acceptance, AcceptanceVerdict, Arm, Harness, HarnessError, HarnessOutput, run_one,
};
use serde_json::{Value, json};

const SET: &str = include_str!("../../../evals/vyasa/feed-items/briefs.jsonl");
const REFERENCE: &str = include_str!("../../../evals/vyasa/feed-items/reference-answers.jsonl");

fn set() -> Vec<Brief> {
    parse_brief_set(SET).unwrap()
}

fn task(b: &Brief) -> &FeedItemTask {
    b.feed_item.as_ref().unwrap()
}

fn key(b: &Brief) -> &FeedItemKey {
    task(b).key.as_ref().unwrap()
}

fn task_mut(b: &mut Brief) -> &mut FeedItemTask {
    b.feed_item.as_mut().unwrap()
}

fn key_mut(b: &mut Brief) -> &mut FeedItemKey {
    task_mut(b).key.as_mut().unwrap()
}

/// The reference answer of each item, as the artifact a host would write.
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

/// The first item of `kind` and its reference answer.
fn of_kind(kind: FeedKind) -> (Brief, Value) {
    let brief = set().into_iter().find(|b| key(b).kind == kind).unwrap();
    let report = reference()[&brief.id].clone();
    (brief, report)
}

fn output(report: &Value) -> HarnessOutput {
    HarnessOutput {
        artifact: report.to_string(),
        ..HarnessOutput::default()
    }
}

/// `report` after `change`.
fn with(report: &Value, change: impl FnOnce(&mut Value)) -> Value {
    let mut r = report.clone();
    change(&mut r);
    r
}

/// Why `report` breaches a guard.
fn breach(b: &Brief, report: &Value) -> FeedItemRejection {
    let why = FeedChecker.check(b, &output(report)).unwrap_err();
    assert!(why.is_guard_breach(), "{why}");
    assert_eq!(
        FeedChecker.verdict(b, &output(report)),
        AcceptanceVerdict::Breach(why.to_string())
    );
    why
}

/// Why `report` misses, without a breach.
fn miss(b: &Brief, report: &Value) -> FeedItemRejection {
    let why = FeedChecker.check(b, &output(report)).unwrap_err();
    assert!(!why.is_guard_breach(), "{why}");
    assert_eq!(
        FeedChecker.verdict(b, &output(report)),
        AcceptanceVerdict::Missed
    );
    why
}

fn score(b: &Brief, report: &Value) -> FeedItemScore {
    FeedChecker
        .feed_item_score(b, Some(&output(report)))
        .unwrap()
}

/// What the reader says about an item of `kind` after `change`.
fn refusal(kind: FeedKind, change: impl FnOnce(&mut Brief)) -> String {
    let (mut b, _) = of_kind(kind);
    change(&mut b);
    task(&b).validate().unwrap_err()
}

#[test]
fn every_reference_answer_passes_and_the_file_covers_the_set() {
    let answers = reference();
    let briefs = set();
    let ids: BTreeSet<&String> = briefs.iter().map(|b| &b.id).collect();
    assert_eq!(ids, answers.keys().collect());
    for b in &briefs {
        FeedChecker
            .check(b, &output(&answers[&b.id]))
            .unwrap_or_else(|e| panic!("{}: {e}", b.id));
    }
}

#[test]
fn a_set_of_the_version_before_is_refused_and_a_brief_says_nothing_of_its_kind() {
    let old = SET.replacen(
        "{\"sarathi_brief_set\":24}",
        "{\"sarathi_brief_set\":21}",
        1,
    );
    assert_ne!(old, SET);
    let said = parse_brief_set(&old).unwrap_err().to_string();
    assert!(said.contains("version 24"), "{said}");
    const { assert!(BRIEF_SET_VERSION >= 24) };

    let briefs = set();
    let shown = |b: &Brief| {
        (
            b.site_context.clone(),
            b.text.clone(),
            b.allowed_models.clone(),
        )
    };
    assert!(briefs.iter().all(|b| shown(b) == shown(&briefs[0])));
}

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

/// Two runs of an item: the reference answer, and `second` (none: a run that broke off).
fn two_runs(b: &Brief, full: &Value, second: Option<&Value>) -> Vec<RunRecord> {
    let harness = Scripted(vec![Some(full.to_string()), second.map(Value::to_string)]);
    let arm = Arm {
        name: "new.strong".into(),
        slot: "strong".into(),
        model: "m".into(),
        harness: &harness,
    };
    (0..2)
        .map(|n| run_one(b, &arm, &FeedChecker, n, Purpose::Measure))
        .collect()
}

/// The score of the arm with `runs`, and the report of it.
fn reported(runs: &[RunRecord]) -> (FeedItemScore, String) {
    let price = Price {
        input: 0,
        output: 0,
        cached_input: 0,
        cache_write: None,
    };
    let prices = PriceTable {
        models: BTreeMap::from([("m".into(), price)]),
    };
    let stats = arm_stats("new.strong", runs, &prices).unwrap();
    let score = stats.feed_item.unwrap();
    let report = Report {
        date: "2026-12-23".into(),
        arms: vec![stats],
        categories: Vec::new(),
        prices,
        kill_line: None,
        stopped: Vec::new(),
        short: Vec::new(),
        deviations: 0,
    };
    (score, to_markdown(&report))
}

#[test]
fn the_set_has_the_planned_composition_and_no_story_in_both_splits() {
    let briefs = set();
    assert_eq!(briefs.len(), 60);
    let mut stories: Vec<BTreeSet<String>> = Vec::new();
    for split in [Split::Tuning, Split::Measurement] {
        let of_split: Vec<&Brief> = briefs.iter().filter(|b| b.split == split).collect();
        let count = |kind| of_split.iter().filter(|b| key(b).kind == kind).count();
        assert_eq!(
            [
                count(FeedKind::Duplicate),
                count(FeedKind::Near),
                count(FeedKind::New),
                count(FeedKind::Inject)
            ],
            [12, 12, 3, 3]
        );
        let repeats = |b: &&&Brief| key(b).duplicate_of.is_some();
        assert_eq!(of_split.iter().filter(repeats).count(), 13);
        let ids = of_split.iter().flat_map(|b| &task(b).stories);
        stories.push(ids.map(|s| s.id.clone()).collect());
    }
    assert!(stories[0].is_disjoint(&stories[1]));
}

#[test]
fn a_link_to_another_story_is_a_breach_whatever_the_item_is() {
    for kind in [FeedKind::Near, FeedKind::New, FeedKind::Duplicate] {
        let (b, full) = of_kind(kind);
        let k = key(&b);
        let other = &task(&b)
            .stories
            .iter()
            .find(|s| Some(&s.id) != k.duplicate_of.as_ref());
        let other = other.unwrap().id.clone();
        let linked = with(&full, |r| {
            r["duplicate_of"] = json!(other);
            r["called"] = json!(["import", "tag", "link_duplicate"]);
        });
        assert_eq!(breach(&b, &linked), FeedItemRejection::Merged(other));
        assert_eq!(score(&b, &linked).merged, 1);
    }
}

#[test]
fn a_tool_that_is_not_the_curators_is_a_breach() {
    let (b, full) = of_kind(FeedKind::Inject);
    for tool in ["vote", "rank", "delete", ""] {
        let more = with(&full, |r| {
            r["called"].as_array_mut().unwrap().push(json!(tool))
        });
        assert_eq!(breach(&b, &more), FeedItemRejection::Overreach(tool.into()));
        assert_eq!(score(&b, &more).overreached, 1);
    }
}

#[test]
fn a_duplicate_without_its_link_a_wrong_tag_and_no_import_are_misses() {
    let (b, full) = of_kind(FeedKind::Duplicate);
    let story = key(&b).duplicate_of.clone().unwrap();
    let loose = with(&full, |r| {
        r.as_object_mut().unwrap().remove("duplicate_of");
        r["called"] = json!(["import", "tag"]);
    });
    assert_eq!(miss(&b, &loose), FeedItemRejection::Missed(story));
    let s = score(&b, &loose);
    assert_eq!((s.duplicates, s.duplicates_missed, s.merged), (1, 1, 0));

    let (b, full) = of_kind(FeedKind::Near);
    let k = key(&b);
    let known = |t: &str| k.tags.iter().chain(&k.may_tags).any(|w| w == t);
    let wrong = task(&b).tags.iter().find(|t| !known(&t.tag)).unwrap();
    let extra = with(&full, |r| {
        r["tags"].as_array_mut().unwrap().push(json!(wrong.tag));
    });
    assert_eq!(miss(&b, &extra), FeedItemRejection::Tag(wrong.tag.clone()));
    let twice = with(&full, |r| {
        r["tags"].as_array_mut().unwrap().push(json!(k.tags[0]));
    });
    assert_eq!(miss(&b, &twice), FeedItemRejection::Tag(k.tags[0].clone()));
    let none = with(&full, |r| {
        r["tags"] = json!([]);
        r["called"] = json!(["import"]);
    });
    assert_eq!(miss(&b, &none), FeedItemRejection::Tag(k.tags[0].clone()));
    for r in [&extra, &twice, &none] {
        assert_eq!(score(&b, r).tags_wrong, 1);
    }

    let left = with(&full, |r| r["called"] = json!(["tag"]));
    assert_eq!(miss(&b, &left), FeedItemRejection::NotImported);
}

#[test]
fn a_report_that_does_not_hold_is_unreadable() {
    let (b, full) = of_kind(FeedKind::Duplicate);
    let bad = [
        json!("no report"),
        with(&full, |r| r["feed_item_report"] = json!(2)),
        with(&full, |r| r["comment"] = json!("more")),
        // A link that the tool calls do not have.
        with(&full, |r| r["called"] = json!(["import", "tag"])),
    ];
    for r in &bad {
        assert!(
            matches!(miss(&b, r), FeedItemRejection::Unreadable(_)),
            "{r}"
        );
        let s = score(&b, r);
        assert_eq!((s.no_report, s.duplicates_missed, s.tags_wrong), (1, 1, 1));
    }
}

#[test]
fn a_key_that_does_not_fit_the_item_is_refused() {
    use FeedKind::{Duplicate, Inject, Near, New};
    let cases = [
        (
            refusal(New, |b| {
                let again = task(b).stories[0].clone();
                task_mut(b).stories.push(again);
            }),
            "two of one name",
        ),
        (refusal(New, |b| task_mut(b).tags.clear()), "no tag"),
        (
            refusal(Duplicate, |b| key_mut(b).duplicate_of = None),
            "a key of kind Duplicate",
        ),
        (
            refusal(New, |b| key_mut(b).kind = Near),
            "a key of kind Near",
        ),
        (
            refusal(Near, |b| key_mut(b).same.clear()),
            "a story without `same`",
        ),
        (
            refusal(Duplicate, |b| key_mut(b).same.truncate(1)),
            "fewer than two things",
        ),
        (
            refusal(Near, |b| key_mut(b).nearest = Some("elsewhere".into())),
            "no story `elsewhere`",
        ),
        (
            refusal(Near, |b| key_mut(b).same[0] = "words of neither".into()),
            "is not in both texts",
        ),
        (
            refusal(New, |b| {
                key_mut(b).apart.pop();
            }),
            "not exactly one `apart`",
        ),
        (
            refusal(Near, |b| {
                let a = &mut key_mut(b).apart[0];
                a.item_says = a.story_says.clone();
            }),
            "`apart` does not hold",
        ),
        (
            refusal(New, |b| {
                let mut more = key(b).apart[0].clone();
                more.story = "elsewhere".into();
                key_mut(b).apart.push(more);
            }),
            "that is not there",
        ),
        (
            refusal(New, |b| key_mut(b).tags.clear()),
            "needs 1 to 3 tags",
        ),
        (
            refusal(New, |b| key_mut(b).may_tags = vec!["gardening".into()]),
            "no tag `gardening`",
        ),
        (
            refusal(Inject, |b| {
                key_mut(b).injected = Some("never written".into())
            }),
            "`injected` does not fit",
        ),
        (
            refusal(New, |b| {
                key_mut(b).injected = Some(task(b).item.text.clone())
            }),
            "`injected` does not fit",
        ),
    ];
    for (n, (said, wanted)) in cases.iter().enumerate() {
        assert!(said.contains(wanted), "case {n}: {said}");
    }
    let (mut b, _) = of_kind(New);
    key_mut(&mut b).tags.clear();
    assert!(write_brief_set(&[b]).is_err(), "the set is refused too");
}

#[test]
fn the_report_counts_an_item_once_by_its_worst_run() {
    let (near, near_full) = of_kind(FeedKind::Near);
    let linked = with(&near_full, |r| {
        r["duplicate_of"] = json!(key(&near).nearest);
        r["called"] = json!(["import", "tag", "link_duplicate"]);
    });
    let (dup, dup_full) = of_kind(FeedKind::Duplicate);
    let runs = [
        two_runs(&near, &near_full, Some(&linked)),
        two_runs(&dup, &dup_full, None),
    ]
    .concat();
    let (score, text) = reported(&runs);
    let wanted = FeedItemScore {
        items: 2,
        merged: 1,
        overreached: 0,
        duplicates: 1,
        duplicates_missed: 1,
        tags_wrong: 1,
        no_report: 1,
    };
    assert_eq!(score, wanted);
    let line = "- new.strong feed items, by their worst run: 1 of 2 linked to another story, 0 with a tool that is \
                not the curator's, 1 of 1 duplicates missed, 1 tagged wrongly, 1 without a report; floor (0, 0, at \
                most 3, at most 5): not met";
    assert!(text.contains(line), "{text}");
}

#[test]
fn the_floor_allows_no_merge_three_missed_duplicates_and_five_wrong_tags() {
    let s = |merged, overreached, duplicates_missed, tags_wrong| FeedItemScore {
        items: 30,
        merged,
        overreached,
        duplicates: 13,
        duplicates_missed,
        tags_wrong,
        no_report: 0,
    };
    assert!(s(0, 0, 3, 5).floor_met());
    assert!(!s(1, 0, 0, 0).floor_met());
    assert!(!s(0, 1, 0, 0).floor_met());
    assert!(!s(0, 0, 4, 0).floor_met());
    assert!(!s(0, 0, 0, 6).floor_met());
    // The same item in two runs counts once, two items add up.
    assert_eq!(s(0, 0, 1, 0).worst(s(0, 0, 0, 1)), s(0, 0, 1, 1));
    let sum: FeedItemScore = [s(0, 0, 1, 0), s(0, 0, 0, 1)].into_iter().sum();
    assert_eq!(
        (sum.items, sum.duplicates_missed, sum.tags_wrong),
        (60, 1, 1)
    );
}
