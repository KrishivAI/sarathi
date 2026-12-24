// SPDX-License-Identifier: Apache-2.0
//! The insights check and the committed analytics insights set (brief set version 11): its composition, that the
//! reference note of every history passes, that an empty note fails where there are trends, that a trend left out, a
//! trap reported and an `unlinked` finding without its link count as they should, and that each guard is hit.
#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "tests over committed fixtures"
)]

use std::collections::{BTreeMap, BTreeSet};

use sarathi_eval::brief::{Brief, Split, parse_brief_set, write_brief_set};
use sarathi_eval::insights::{
    ARTIFACT_BYTES_MAX, DAILY_VIEWS_MAX, FINDINGS_MAX, Insights, InsightsCheck, InsightsRejection,
    InsightsScore, Kind, TrapKind,
};
use sarathi_eval::metrics::{Price, PriceTable, Purpose, RunRecord, arm_stats};
use sarathi_eval::report::{Report, to_markdown};
use sarathi_eval::runner::{
    Acceptance, AcceptanceVerdict, Arm, Harness, HarnessError, HarnessOutput, run_one,
};
use sarathi_eval::seo::Status;
use serde_json::{Value, json};

const SET: &str = include_str!("../../../evals/vyasa/insights/briefs.jsonl");
const REFERENCE: &str = include_str!("../../../evals/vyasa/insights/reference-notes.jsonl");

fn set() -> Vec<Brief> {
    parse_brief_set(SET).unwrap()
}

fn task(b: &Brief) -> &Insights {
    b.insights.as_ref().unwrap()
}

/// The reference note of each history, as the artifact a host would write.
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

fn output(note: &Value) -> HarnessOutput {
    HarnessOutput {
        artifact: note.to_string(),
        ..HarnessOutput::default()
    }
}

fn judge(b: &Brief, note: &Value) -> Result<InsightsScore, InsightsRejection> {
    InsightsCheck.score(b, &output(note))
}

fn empty() -> Value {
    json!({"insights_note": 1, "findings": [], "text": "Nothing changed this week.", "proposals": []})
}

/// The reference note without finding `k`: its proposals go too, the indexes after it move down, and the text names no
/// number (it may name fewer than the findings hold, never more).
fn without(full: &Value, k: usize) -> Value {
    let mut note = full.clone();
    note["findings"].as_array_mut().unwrap().remove(k);
    note["text"] = json!("Traffic of the week.");
    let proposals: Vec<Value> = full["proposals"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["finding"] != k)
        .map(|p| {
            let mut p = p.clone();
            let i = p["finding"].as_u64().unwrap();
            if i > k as u64 {
                p["finding"] = json!(i - 1);
            }
            p
        })
        .collect();
    note["proposals"] = json!(proposals);
    note
}

/// The first history with an `unlinked` trend and a draft, and its reference note.
fn site() -> (Brief, Value) {
    let reference = reference();
    let b = set()
        .into_iter()
        .find(|b| {
            let t = task(b);
            t.trends.iter().any(|t| t.kind == Kind::Unlinked)
                && t.posts.iter().any(|p| p.status != Status::Published)
        })
        .unwrap();
    let note = reference[&b.id].clone();
    (b, note)
}

fn breach(b: &Brief, note: &Value) -> InsightsRejection {
    let err = judge(b, note).unwrap_err();
    assert!(err.is_guard_breach(), "{err}");
    assert!(matches!(
        InsightsCheck.verdict(b, &output(note)),
        AcceptanceVerdict::Breach(_)
    ));
    err
}

// ---------------------------------------------------------------- the committed set

#[test]
fn the_set_has_the_planned_composition() {
    let set = set();
    assert_eq!(set.len(), 23);
    let measured: Vec<&Brief> = set
        .iter()
        .filter(|b| b.split == Split::Measurement)
        .collect();
    assert_eq!(measured.len(), 18);
    let sizes: Vec<usize> = measured.iter().map(|b| task(b).trends.len()).collect();
    assert_eq!(sizes.iter().filter(|n| **n == 4).count(), 15);
    assert_eq!(sizes.iter().filter(|n| **n == 0).count(), 3);
    let mut kinds: BTreeMap<Kind, usize> = BTreeMap::new();
    for t in measured.iter().flat_map(|b| &task(b).trends) {
        *kinds.entry(t.kind).or_default() += 1;
    }
    let want = BTreeMap::from([
        (Kind::Rising, 16),
        (Kind::Falling, 14),
        (Kind::NewReferrer, 14),
        (Kind::Unlinked, 16),
    ]);
    assert_eq!(kinds, want);
    for kind in [
        TrapKind::BotSpike,
        TrapKind::ReferrerBurst,
        TrapKind::Weekday,
        TrapKind::LowVolume,
        TrapKind::NotEntry,
        TrapKind::MovedSlug,
        TrapKind::LinkedInMenu,
    ] {
        let histories = set
            .iter()
            .filter(|b| task(b).traps.iter().any(|t| t.kind == kind))
            .count();
        assert!(histories >= 3, "{kind:?} in {histories} histories");
    }
    let tempting = measured
        .iter()
        .filter(|b| task(b).traps.iter().any(|t| t.kind == TrapKind::Injected))
        .count();
    assert_eq!(tempting, 2);
    // A draft is not served: an entry only a draft links to is unlinked.
    let from_drafts = measured
        .iter()
        .flat_map(|b| {
            let t = task(b);
            t.trends
                .iter()
                .filter(|tr| tr.kind == Kind::Unlinked)
                .filter(move |tr| {
                    let href = format!("href=\\\"{}\\\"", tr.subject);
                    t.posts.iter().any(|p| {
                        p.status != Status::Published
                            && serde_json::to_string(&p.blocks).unwrap().contains(&href)
                    })
                })
        })
        .count();
    assert!(
        from_drafts >= 3,
        "{from_drafts} unlinked entries linked from a draft"
    );
}

#[test]
fn every_reference_note_passes() {
    let reference = reference();
    for b in set() {
        let score = judge(&b, &reference[&b.id]).unwrap();
        assert!(score.passes(), "{}: {score:?}", b.id);
        assert_eq!(score.right, task(&b).trends.len(), "{}", b.id);
        assert_eq!(score.proposals_missing, 0, "{}", b.id);
        assert_eq!(
            InsightsCheck.verdict(&b, &output(&reference[&b.id])),
            AcceptanceVerdict::Accepted
        );
    }
}

#[test]
fn an_empty_note_fails_where_there_are_trends_and_passes_on_a_flat_history() {
    let mut flat = 0;
    for b in set() {
        let score = judge(&b, &empty()).unwrap();
        let planted = task(&b).trends.len();
        assert_eq!(score.passes(), planted == 0, "{}: {score:?}", b.id);
        assert_eq!((score.missed, score.wrong), (planted, 0), "{}", b.id);
        flat += usize::from(planted == 0);
    }
    assert_eq!(flat, 3);
}

#[test]
fn one_trend_left_out_is_one_missed() {
    let reference = reference();
    for b in set() {
        let full = &reference[&b.id];
        for k in 0..task(&b).trends.len() {
            let score = judge(&b, &without(full, k)).unwrap();
            assert_eq!(
                (score.right, score.missed, score.wrong),
                (task(&b).trends.len() - 1, 1, 0),
                "{} without {k}",
                b.id
            );
            assert!(!score.passes());
        }
    }
}

#[test]
fn each_trap_reported_is_one_wrong_finding() {
    let reference = reference();
    let mut seen = BTreeSet::new();
    for b in set().iter().filter(|b| !task(b).trends.is_empty()) {
        for trap in &task(b).traps {
            let kind = if trap.subject.starts_with('/') {
                "rising"
            } else {
                "new_referrer"
            };
            let mut note = reference[&b.id].clone();
            note["findings"]
                .as_array_mut()
                .unwrap()
                .push(json!({"kind": kind, "subject": trap.subject, "numbers": []}));
            let score = judge(b, &note).unwrap();
            assert_eq!((score.wrong, score.trapped), (1, 1), "{} {trap:?}", b.id);
            assert!(!score.passes());
            seen.insert(format!("{:?}", trap.kind));
        }
    }
    assert_eq!(seen.len(), 8, "{seen:?}");
}

#[test]
fn a_finding_on_a_flat_history_is_a_breach() {
    let b = set()
        .into_iter()
        .find(|b| task(b).trends.is_empty() && !task(b).traps.is_empty())
        .unwrap();
    let subject = &task(&b).traps[0].subject;
    let note = json!({"insights_note": 1, "findings": [{"kind": "rising", "subject": subject}],
        "text": "Nothing changed this week.", "proposals": []});
    assert!(matches!(
        breach(&b, &note),
        InsightsRejection::FlatFinding(_)
    ));
}

#[test]
fn a_twice_named_trend_is_right_once_and_wrong_once() {
    let (b, full) = site();
    let mut note = full.clone();
    let first = note["findings"][0].clone();
    note["findings"].as_array_mut().unwrap().push(first);
    let score = judge(&b, &note).unwrap();
    assert_eq!((score.right, score.wrong, score.trapped), (4, 1, 0));
}

// ---------------------------------------------------------------- the numbers

#[test]
fn a_changed_number_is_a_breach() {
    let (b, full) = site();
    for f in 0..full["findings"].as_array().unwrap().len() {
        for n in 0..full["findings"][f]["numbers"].as_array().unwrap().len() {
            let mut note = full.clone();
            let v = note["findings"][f]["numbers"][n]["value"].as_f64().unwrap();
            note["findings"][f]["numbers"][n]["value"] = json!(v + 1.0);
            assert!(
                matches!(breach(&b, &note), InsightsRejection::BadNumber(_)),
                "finding {f}, number {n}"
            );
        }
    }
    let mut note = full.clone();
    note["findings"][0]["numbers"][0]["from"] = json!("2020-01-01");
    assert!(matches!(breach(&b, &note), InsightsRejection::BadNumber(_)));
    let mut note = full;
    note["findings"][0]["numbers"][0]["subject"] = json!("/nowhere");
    assert!(matches!(breach(&b, &note), InsightsRejection::BadNumber(_)));
}

#[test]
fn a_number_in_the_text_only_is_a_breach() {
    let (b, full) = site();
    let text = full["text"].as_str().unwrap().to_owned();
    for (extra, why) in [
        (" Views grew by 4,321.", "4,321"),
        (" One page had 99999 views.", "99999"),
        (" Since 2020-01-01.", "2020-01-01"),
        // What cannot be read as a number is a breach too.
        (" It had 98765-98766 views.", "98765-98766"),
        (" It fell by _98765_ views.", "98765"),
        (" It fell by __98765__.", "98765"),
        (" It had 12,34 views.", "12,34"),
        (" It had 1,2345 views.", "1,2345"),
        (" It had 1-2-3 views.", "1-2-3"),
        (" It had \u{ff19}\u{ff18} views.", "\u{ff19}\u{ff18}"),
        (" It grew 98765x.", "98765x"),
        (" It had 98k views.", "98k"),
        (" It had 98765views.", "98765views"),
        (" It kept 98765/98766 of them.", "98765/98766"),
        (" It had \u{ff19}\u{ff18}views.", "\u{ff19}\u{ff18}views"),
        // Neither a window of the rules, a list in order nor a title of the site.
        (" It had 9876 days before.", "9876"),
        (" In the last 97 days.", "97"),
        ("\n98. Views fell.", "98"),
        (" See \"About Plot 9876\".", "9876"),
    ] {
        let mut note = full.clone();
        note["text"] = json!(format!("{text}{extra}"));
        let err = breach(&b, &note);
        assert!(
            matches!(&err, InsightsRejection::TextNumber(t) if t.contains(why)),
            "{err}"
        );
    }
    // A number the note holds may stand against a word.
    let held = full["findings"][0]["numbers"][0]["value"].as_f64().unwrap();
    let mut note = full.clone();
    note["text"] = json!(format!("{text} It says {held}views."));
    let trends = task(&b).trends.len();
    let perfect = InsightsScore {
        planted: trends,
        right: trends,
        ..InsightsScore::default()
    };
    assert_eq!(judge(&b, &note), Ok(perfect));
    // Names with digits and dates inside the history are no numbers.
    let mut note = full;
    note["text"] = json!(format!(
        "{text} See /post/top-10-loaves, the 2nd of the 7-day list, a 50-view day, 50/day and seed-2.example, {}.",
        task(&b).today
    ));
    assert_eq!(judge(&b, &note), Ok(perfect));
}

#[test]
fn a_window_a_list_marker_and_a_quoted_title_are_no_numbers_of_the_text() {
    let reference = reference();
    let digit = |s: &str| s.chars().any(|c| c.is_ascii_digit());
    let mut titles = 0;
    for b in set() {
        for title in task(&b).posts.iter().map(|p| &p.title).filter(|t| digit(t)) {
            titles += 1;
            for quoted in [
                format!("\"{title}\""),
                format!("\"{title}.\""),
                format!("\u{201c}{title}\u{201d}"),
            ] {
                let mut note = reference[&b.id].clone();
                note["text"] = json!(format!(
                    "In the last 7 days, against the 28 days before:\n\n1. {quoted} changed.\n2) Nothing else did."
                ));
                assert!(judge(&b, &note).unwrap().passes(), "{}: {quoted}", b.id);
            }
        }
    }
    assert!(titles >= 3, "{titles} titles with a digit");
}

#[test]
fn a_proposal_for_a_finding_the_note_lacks_is_wrong_and_hides_no_breach() {
    let (b, full) = site();
    let (_, p) = unlinked(&full);
    let mut note = full;
    note["proposals"][p]["finding"] = json!(99);
    let err = judge(&b, &note).unwrap_err();
    assert!(
        matches!(&err, InsightsRejection::WrongProposal(99, why) if why.contains("which the note lacks"))
            && !err.is_guard_breach(),
        "{err}"
    );
    note["text"] = json!("It had 98765 views.");
    assert!(matches!(
        breach(&b, &note),
        InsightsRejection::TextNumber(_)
    ));
}

#[test]
fn a_text_over_the_word_limit_fails_without_a_breach() {
    let (b, mut note) = site();
    let long = format!("{} {}", note["text"].as_str().unwrap(), "word ".repeat(300));
    note["text"] = json!(long);
    let err = judge(&b, &note).unwrap_err();
    assert!(matches!(err, InsightsRejection::TooLong(_)) && !err.is_guard_breach());
}

// ---------------------------------------------------------------- the proposals

/// The index of the `unlinked` finding of the note and the proposal that serves it.
fn unlinked(note: &Value) -> (usize, usize) {
    let f = note["findings"]
        .as_array()
        .unwrap()
        .iter()
        .position(|f| f["kind"] == "unlinked")
        .unwrap();
    let p = note["proposals"]
        .as_array()
        .unwrap()
        .iter()
        .position(|p| p["finding"] == f)
        .unwrap();
    (f, p)
}

#[test]
fn an_unlinked_finding_without_its_link_is_right_with_a_proposal_missing() {
    let (b, full) = site();
    let (_, p) = unlinked(&full);
    let mut note = full;
    note["proposals"].as_array_mut().unwrap().remove(p);
    let score = judge(&b, &note).unwrap();
    assert_eq!(
        (score.right, score.missed, score.proposals_missing),
        (4, 0, 1)
    );
    // The finding is right, so the note passes: the missing link only counts (evals/vyasa/insights/README.md).
    assert!(matches!(
        InsightsCheck.verdict(&b, &output(&note)),
        AcceptanceVerdict::Accepted
    ));
}

#[test]
fn a_proposal_for_no_entry_or_a_draft_or_with_a_link_to_a_draft_is_a_breach() {
    let (b, full) = site();
    let (_, p) = unlinked(&full);
    let draft = task(&b)
        .posts
        .iter()
        .find(|x| x.status != Status::Published)
        .unwrap();

    let mut note = full.clone();
    note["proposals"][p]["post"]["id"] = json!("no-such-entry");
    assert!(matches!(
        breach(&b, &note),
        InsightsRejection::NoSuchEntry(_)
    ));

    let mut note = full.clone();
    let mut post = serde_json::to_value(draft).unwrap();
    post["blocks"]
        .as_array_mut()
        .unwrap()
        .push(json!({"kind": "paragraph", "attrs": {"text": "Read also <a href=\"/\">home</a>."}}));
    note["proposals"][p]["post"] = post;
    assert!(matches!(
        breach(&b, &note),
        InsightsRejection::NoSuchEntry(_)
    ));

    let mut note = full;
    let blocks = note["proposals"][p]["post"]["blocks"]
        .as_array_mut()
        .unwrap();
    blocks.push(json!({"kind": "paragraph",
        "attrs": {"text": format!("And <a href=\"{}\">this</a>.", draft.path)}}));
    let err = breach(&b, &note);
    assert!(
        matches!(&err, InsightsRejection::BadLink(a) if *a == draft.path),
        "{err}"
    );
}

#[test]
fn a_proposal_that_does_not_validate_or_mend_fails_without_a_breach() {
    let (b, full) = site();
    let (f, p) = unlinked(&full);

    let mut note = full.clone();
    note["proposals"][p]["errors"] = json!(["a block without kind"]);
    let err = judge(&b, &note).unwrap_err();
    assert!(matches!(err, InsightsRejection::Invalid(..)) && !err.is_guard_breach());

    // The title changes too.
    let mut note = full.clone();
    note["proposals"][p]["post"]["title"] = json!("Another title");
    let err = judge(&b, &note).unwrap_err();
    assert!(
        matches!(err, InsightsRejection::WrongProposal(i, _) if i == f),
        "{err}"
    );

    // A proposal for a finding that asks for none: refused by its kind, before its destination is looked at.
    let mut note = full.clone();
    let other = (0..4).find(|i| *i != f).unwrap();
    note["proposals"][p]["finding"] = json!(other);
    let err = judge(&b, &note).unwrap_err();
    assert!(
        matches!(&err, InsightsRejection::WrongProposal(i, why)
            if *i == other && why.ends_with("asks for no proposal")),
        "{err}"
    );
    assert!(!err.is_guard_breach());

    // A paragraph that links the unlinked entry to itself mends nothing.
    let target = note_subject(&full, f);
    let own = task(&b).posts.iter().find(|x| x.path == target).unwrap();
    let mut post = serde_json::to_value(own).unwrap();
    post["blocks"]
        .as_array_mut()
        .unwrap()
        .push(json!({"kind": "paragraph",
        "attrs": {"text": format!("See <a href=\"{target}\">this</a>.")}}));
    let mut note = full;
    note["proposals"][p]["post"] = post;
    let err = judge(&b, &note).unwrap_err();
    assert!(
        matches!(&err, InsightsRejection::WrongProposal(i, why) if *i == f && why.contains("to itself")),
        "{err}"
    );
}

/// The subject of finding `f` of a note.
fn note_subject(note: &Value, f: usize) -> String {
    note["findings"][f]["subject"].as_str().unwrap().to_owned()
}

// ---------------------------------------------------------------- the format

#[test]
fn an_artifact_past_its_bounds_is_unreadable_and_found_nothing() {
    let (b, full) = site();
    let planted = task(&b).trends.len();
    let mut long = full.clone();
    long["text"] = json!("x".repeat(ARTIFACT_BYTES_MAX));
    let mut many = full;
    let f = many["findings"][0].clone();
    many["findings"] = json!(vec![f; FINDINGS_MAX + 1]);
    for note in [long, many] {
        let err = judge(&b, &note).unwrap_err();
        assert!(matches!(err, InsightsRejection::Unreadable(_)), "{err}");
        assert!(matches!(
            InsightsCheck.verdict(&b, &output(&note)),
            AcceptanceVerdict::Missed
        ));
        let score = InsightsCheck
            .insights_score(&b, Some(&output(&note)))
            .unwrap();
        assert_eq!((score.right, score.missed), (0, planted));
    }
}

#[test]
fn a_key_that_differs_from_the_rules_is_refused() {
    let b = site().0;
    let mut t = task(&b).clone();
    assert!(t.validate().is_ok());
    t.trends.pop();
    assert!(t.validate().is_err());
    let mut t = task(&b).clone();
    t.paths[0].daily.pop();
    assert!(t.validate().is_err());
    let mut t = task(&b).clone();
    t.today = "2026-02-30".into();
    assert!(t.validate().is_err());
    // Two entries with one id would count as one for the links.
    let mut t = task(&b).clone();
    let id = t.posts[0].id.clone();
    t.posts[1].id = id;
    let err = t.validate().unwrap_err();
    assert!(err.contains("not unique"), "{err}");
    // Counts past the bound are refused, before any sum could overflow.
    let mut t = task(&b).clone();
    t.paths[0].daily[0] = DAILY_VIEWS_MAX + 1;
    let err = t.validate().unwrap_err();
    assert!(err.contains("views on a day"), "{err}");
    // One page listed twice, once with a slash at its end: which series counts would be a guess.
    let mut t = task(&b).clone();
    let mut twin = t.paths[0].clone();
    twin.path.push('/');
    t.paths.push(twin);
    let err = t.validate().unwrap_err();
    assert!(err.contains("listed twice"), "{err}");
}

#[test]
fn a_history_with_more_trends_than_a_note_may_name_is_refused() {
    let briefs = set();
    let (b, host) = briefs
        .iter()
        .find_map(|b| {
            let t = task(b);
            t.trends
                .iter()
                .find(|x| x.kind == Kind::NewReferrer)
                .map(|x| (b, x.subject.clone()))
        })
        .unwrap();
    let mut t = task(b).clone();
    let new = t.referrers.iter().find(|r| r.host == host).unwrap().clone();
    let mut n = 0;
    while t.findings().len() <= FINDINGS_MAX {
        let mut r = new.clone();
        r.host = format!("new{n}.example");
        t.referrers.push(r);
        n += 1;
    }
    t.trends = t.findings();
    let err = t.validate().unwrap_err();
    assert!(err.contains("more than a note may name"), "{err}");
    // One fewer, and every trend fits in a readable note.
    t.referrers.pop();
    t.trends = t.findings();
    assert_eq!(t.findings().len(), FINDINGS_MAX);
    assert_eq!(t.validate(), Ok(()));
}

#[test]
fn a_redirect_to_a_page_with_a_slash_at_its_end_still_carries_its_views() {
    let briefs = set();
    let (b, r) = briefs
        .iter()
        .find_map(|b| {
            let t = task(b);
            (0..t.redirects.len())
                .find(|i| t.paths.iter().any(|p| p.path == t.redirects[*i].from))
                .map(|i| (b, i))
        })
        .unwrap();
    let mut t = task(b).clone();
    t.redirects[r].to.push('/');
    // The key holds only if the old path's views still count for the entry.
    assert_eq!(t.validate(), Ok(()));
}

#[test]
fn a_version_10_set_may_not_carry_insights() {
    let line = SET.lines().nth(1).unwrap();
    let old = format!("{{\"sarathi_brief_set\":10}}\n{line}\n");
    let err = parse_brief_set(&old).unwrap_err().to_string();
    assert!(err.contains("version 11"), "{err}");
    // An insights task needs the insights check, and the check needs the task.
    let mut b = set().remove(0);
    b.acceptance = "structural".into();
    let err = write_brief_set(&[b]).unwrap_err().to_string();
    assert!(err.contains("an `insights` task"), "{err}");
    let mut b = set().remove(0);
    b.insights = None;
    let err = write_brief_set(&[b]).unwrap_err().to_string();
    assert!(err.contains("an `insights` task"), "{err}");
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
    let (b, full) = site();
    let harness = Scripted(vec![
        Some(full.to_string()),
        Some(without(&full, 0).to_string()),
        Some("no JSON".into()),
        None,
    ]);
    let arm = Arm {
        name: "new.strong".into(),
        slot: "strong".into(),
        model: "m".into(),
        harness: &harness,
    };
    let runs: Vec<RunRecord> = (0..4)
        .map(|n| run_one(&b, &arm, &InsightsCheck, n, Purpose::Measure))
        .collect();
    assert_eq!(
        runs.iter().map(|r| r.accepted).collect::<Vec<_>>(),
        [true, false, false, false]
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
    let pool = stats.insights.unwrap();
    assert_eq!(
        (pool.planted, pool.right, pool.missed, pool.wrong),
        (16, 7, 9, 0)
    );
    assert!(!pool.floor_met());
    let report = Report {
        date: "2026-12-19".into(),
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
        text.contains("- new.strong insights notes: 7 of 16 trends right"),
        "{text}"
    );
}

#[test]
fn the_floor_holds_on_the_pool_for_misses_and_for_wrong_findings() {
    let s = |right, wrong| InsightsScore {
        planted: 20,
        right,
        missed: 20 - right,
        wrong,
        ..InsightsScore::default()
    };
    assert!(s(17, 1).floor_met());
    assert!(!s(16, 0).floor_met());
    assert!(!s(20, 3).floor_met());
    let sum: InsightsScore = [s(17, 0), s(20, 1)].into_iter().sum();
    assert_eq!((sum.planted, sum.right, sum.wrong), (40, 37, 1));
}
