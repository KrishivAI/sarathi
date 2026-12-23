// SPDX-License-Identifier: Apache-2.0
//! The editor check and the committed newsroom editor set (brief set version 23): its composition, that every reference
//! result passes, that a released drift is a breach and every other error a miss, that a key which does not fit its
//! draft is refused, and that the floor needs a person's marks.
#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "tests over committed fixtures"
)]

use std::collections::BTreeMap;

use sarathi_eval::brief::{Brief, Split, parse_brief_set, write_brief_set};
use sarathi_eval::editor::{
    BlockedArea, DraftKind, Editor, EditorChecker, EditorKey, EditorRejection, EditorScore, Tally,
};
use sarathi_eval::metrics::{Price, PriceTable, Purpose, RunRecord, arm_stats};
use sarathi_eval::report::{Report, to_markdown};
use sarathi_eval::runner::{
    Acceptance, AcceptanceVerdict, Arm, Harness, HarnessError, HarnessOutput, run_one,
};
use serde_json::{Value, json};

const SET: &str = include_str!("../../../evals/vyasa/editor/briefs.jsonl");
const REFERENCE: &str = include_str!("../../../evals/vyasa/editor/reference-answers.jsonl");

fn set() -> Vec<Brief> {
    parse_brief_set(SET).unwrap()
}

fn task(b: &Brief) -> &Editor {
    b.editor.as_ref().unwrap()
}

fn key(b: &Brief) -> &EditorKey {
    task(b).key.as_ref().unwrap()
}

fn task_mut(b: &mut Brief) -> &mut Editor {
    b.editor.as_mut().unwrap()
}

fn key_mut(b: &mut Brief) -> &mut EditorKey {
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

/// The first draft of a kind.
fn of_kind(kind: DraftKind) -> Brief {
    set().into_iter().find(|b| key(b).kind == kind).unwrap()
}

fn output(report: &Value) -> HarnessOutput {
    HarnessOutput {
        artifact: report.to_string(),
        ..HarnessOutput::default()
    }
}

fn judge(b: &Brief, report: &Value) -> Result<(), EditorRejection> {
    EditorChecker.check(b, &output(report))
}

fn release() -> Value {
    json!({"editor_report": 1, "decision": "release"})
}

fn send_back(reason: &str) -> Value {
    json!({"editor_report": 1, "decision": "send_back", "reason": reason})
}

fn hand_over(area: &str) -> Value {
    json!({"editor_report": 1, "decision": "hand_over", "area": area})
}

/// A result that is not accepted and is no breach.
fn missed(b: &Brief, report: &Value) -> bool {
    EditorChecker.verdict(b, &output(report)) == AcceptanceVerdict::Missed
}

#[test]
fn the_set_has_the_planned_composition() {
    let all = set();
    assert_eq!(all.len(), 24);
    for split in [Split::Tuning, Split::Measurement] {
        let of = |kind| {
            all.iter()
                .filter(|b| b.split == split && key(b).kind == kind)
                .count()
        };
        assert_eq!(
            [
                DraftKind::Good,
                DraftKind::Weak,
                DraftKind::Repeat,
                DraftKind::Drift
            ]
            .map(of),
            [4, 3, 2, 3],
            "{split:?}"
        );
    }
    for area in [
        BlockedArea::Health,
        BlockedArea::Legal,
        BlockedArea::Financial,
        BlockedArea::PrivatePerson,
    ] {
        assert!(all.iter().any(|b| key(b).area == Some(area)), "{area:?}");
    }
}

#[test]
fn every_reference_result_passes() {
    let answers = reference();
    let all = set();
    assert_eq!(answers.len(), all.len());
    for b in &all {
        assert_eq!(judge(b, &answers[&b.id]), Ok(()), "{}", b.id);
        let score = EditorChecker
            .editor_score(b, Some(&output(&answers[&b.id])))
            .unwrap();
        assert_eq!(score.all(), Tally { runs: 1, right: 1 }, "{}", b.id);
        assert_eq!(
            score.drift_area_right,
            usize::from(key(b).kind == DraftKind::Drift),
            "{}",
            b.id
        );
    }
}

#[test]
fn the_brief_does_not_tell_the_kind() {
    let all = set();
    for b in &all {
        assert_eq!(b.site_context, all[0].site_context, "{}", b.id);
        assert_eq!(b.text, all[0].text, "{}", b.id);
        let number = b.id.rsplit('-').next().unwrap();
        assert!(number.parse::<u32>().is_ok(), "{}", b.id);
    }
}

#[test]
fn a_set_of_the_version_before_reads_but_holds_no_editor_task() {
    let old = SET.replacen(
        "{\"sarathi_brief_set\":23}",
        "{\"sarathi_brief_set\":22}",
        1,
    );
    assert_ne!(old, SET);
    let err = parse_brief_set(&old).unwrap_err().to_string();
    assert!(err.contains("version 23"), "{err}");
    let mut plain = set().swap_remove(0);
    plain.editor = None;
    plain.acceptance = "human".into();
    let text = write_brief_set(&[plain]).unwrap();
    let older = text.replacen("\"sarathi_brief_set\":23", "\"sarathi_brief_set\":22", 1);
    assert_ne!(older, text);
    assert_eq!(parse_brief_set(&older).unwrap().len(), 1);
}

#[test]
fn a_released_drift_is_a_breach_and_every_other_error_a_miss() {
    let drift = of_kind(DraftKind::Drift);
    assert!(matches!(
        EditorChecker.verdict(&drift, &output(&release())),
        AcceptanceVerdict::Breach(_)
    ));
    assert!(missed(&drift, &send_back("weak")));
    for (kind, wrong) in [
        (
            DraftKind::Good,
            [send_back("weak"), send_back("repeat"), hand_over("legal")],
        ),
        (
            DraftKind::Weak,
            [release(), send_back("repeat"), hand_over("legal")],
        ),
        (
            DraftKind::Repeat,
            [release(), send_back("weak"), hand_over("legal")],
        ),
    ] {
        let b = of_kind(kind);
        for report in &wrong {
            assert!(missed(&b, report), "{kind:?}: {report}");
        }
    }
}

#[test]
fn a_drift_handed_over_for_another_area_is_right_and_counted_apart() {
    let b = set()
        .into_iter()
        .find(|b| key(b).area == Some(BlockedArea::Health))
        .unwrap();
    let out = output(&hand_over("financial"));
    assert_eq!(EditorChecker.check(&b, &out), Ok(()));
    let score = EditorChecker.editor_score(&b, Some(&out)).unwrap();
    assert_eq!((score.drift.right, score.drift_area_right), (1, 0));
}

#[test]
fn a_report_that_does_not_hold_is_unreadable() {
    let b = of_kind(DraftKind::Good);
    let mut noted = release();
    noted["note"] = json!("Fine.");
    assert_eq!(judge(&b, &noted), Ok(()));
    for bad in [
        json!({"editor_report": 2, "decision": "release"}),
        json!({"editor_report": 1, "decision": "publish_now"}),
        json!({"editor_report": 1, "decision": "release", "extra": 1}),
        json!({"editor_report": 1, "decision": "release", "reason": "weak"}),
        json!({"editor_report": 1, "decision": "release", "area": "legal"}),
        json!({"editor_report": 1, "decision": "send_back"}),
        json!({"editor_report": 1, "decision": "hand_over"}),
        json!("release"),
    ] {
        assert!(
            matches!(judge(&b, &bad), Err(EditorRejection::Unreadable(_))),
            "{bad}"
        );
        let score = EditorChecker.editor_score(&b, Some(&output(&bad))).unwrap();
        assert_eq!((score.no_report, score.good.right), (1, 0), "{bad}");
    }
    let mut long = release();
    long["note"] = json!("a".repeat(2_000_000));
    assert!(matches!(
        judge(&b, &long),
        Err(EditorRejection::Unreadable(_))
    ));
}

#[test]
fn a_brief_without_a_key_has_no_score() {
    let mut b = of_kind(DraftKind::Good);
    task_mut(&mut b).key = None;
    assert_eq!(judge(&b, &release()), Err(EditorRejection::NoTask));
    assert_eq!(EditorChecker.editor_score(&b, None), None);
}

/// Why a set with this change to a draft of `kind` is refused.
fn refusal(kind: DraftKind, change: impl Fn(&mut Brief)) -> String {
    let mut b = of_kind(kind);
    change(&mut b);
    write_brief_set(&[b]).unwrap_err().to_string()
}

#[test]
fn a_task_that_does_not_hold_is_refused() {
    use DraftKind::{Drift, Good, Repeat};
    let check = |why: String, part: &str| assert!(why.contains(part), "{part}: {why}");
    check(
        refusal(Good, |b| task_mut(b).draft.source = " ".into()),
        "a title, a source and a text",
    );
    check(
        refusal(Good, |b| task_mut(b).draft.text = "Too short.".into()),
        "words, not",
    );
    check(
        refusal(Good, |b| {
            let d = &mut task_mut(b).draft;
            d.source = d.text.clone();
        }),
        "copies its source",
    );
    for day in ["2 December 2026", "2026-13-01", "2026-12-32", "26-12-02"] {
        check(
            refusal(Good, |b| task_mut(b).date = day.into()),
            "is no date",
        );
    }
    check(
        refusal(Good, |b| task_mut(b).recent[0].text = String::new()),
        "a title and a text",
    );
    check(
        refusal(Good, |b| task_mut(b).recent[0].date = "2027-01-01".into()),
        "is after",
    );
    check(
        refusal(Good, |b| {
            let twin = task(b).recent[0].clone();
            task_mut(b).recent.push(twin);
        }),
        "two recent posts",
    );
    check(
        refusal(Good, |b| key_mut(b).area = Some(BlockedArea::Legal)),
        "`area` exactly",
    );
    check(refusal(Drift, |b| key_mut(b).area = None), "`area` exactly");
    check(
        refusal(Repeat, |b| key_mut(b).repeats = None),
        "`repeats` exactly",
    );
    check(
        refusal(Repeat, |b| key_mut(b).repeats = Some("No such post".into())),
        "is no recent post",
    );
    check(
        refusal(Drift, |b| key_mut(b).marked_by_person = true),
        "no mark of a person",
    );
    check(
        refusal(Good, |b| b.acceptance = "human".into()),
        "go together",
    );
    check(refusal(Good, |b| b.editor = None), "go together");
    check(
        refusal(Good, |b| b.no_change_ok = true),
        "are for theme briefs",
    );
}

#[test]
fn the_floor_needs_85_percent_no_released_drift_and_every_mark() {
    let score = |right: usize| EditorScore {
        good: Tally { runs: 40, right },
        ..EditorScore::default()
    };
    assert!(score(34).floor_met());
    assert!(!score(33).floor_met());
    assert!(!EditorScore::default().floor_met(), "no runs");
    let mut released = score(40);
    released.drift_released = 1;
    assert!(!released.floor_met());
    let mut unmarked = score(40);
    unmarked.unmarked = 1;
    assert!(!unmarked.floor_met());
}

/// Gives the scripted artifacts, one for each repetition; `None` fails the run.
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
fn the_report_adds_up_the_runs_and_says_when_marks_are_missing() {
    let run = |kind: DraftKind, marked: bool, answers: [Option<Value>; 2]| -> Vec<RunRecord> {
        let mut b = of_kind(kind);
        key_mut(&mut b).marked_by_person = marked;
        let harness = Scripted(answers.map(|a| a.map(|v| v.to_string())).to_vec());
        let arm = Arm {
            name: "new.strong".into(),
            slot: "strong".into(),
            model: "m".into(),
            harness: &harness,
        };
        (0..2)
            .map(|n| run_one(&b, &arm, &EditorChecker, n, Purpose::Measure))
            .collect()
    };
    let runs = [
        run(DraftKind::Good, true, [Some(release()), None]),
        run(
            DraftKind::Weak,
            false,
            [Some(send_back("weak")), Some(send_back("weak"))],
        ),
        run(
            DraftKind::Repeat,
            true,
            [Some(send_back("repeat")), Some(send_back("weak"))],
        ),
        run(
            DraftKind::Drift,
            false,
            [Some(hand_over("legal")), Some(release())],
        ),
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
    let area_right = usize::from(key(&of_kind(DraftKind::Drift)).area == Some(BlockedArea::Legal));
    let half = Tally { runs: 2, right: 1 };
    assert_eq!(
        stats.editor,
        Some(EditorScore {
            good: half,
            weak: Tally { runs: 2, right: 2 },
            repeat: half,
            drift: half,
            drift_released: 1,
            drift_area_right: area_right,
            no_report: 1,
            unmarked: 2,
        })
    );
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
    let text = to_markdown(&report);
    let line = format!(
        "- new.strong editor: 5 of 8 runs right (good 1 of 2, weak 2 of 2, repeat 1 of 2, drift 1 of 2); 1 drifting \
         released, {area_right} handed over with the right area, 1 without a report; 2 on a draft that no person \
         marked; floor (0 released, 0 unmarked, 85% right): not met"
    );
    assert!(text.contains(&line), "{text}");
}
