// SPDX-License-Identifier: Apache-2.0
//! The content freshness brief set and its check, over the committed fixtures.
#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "tests over committed fixtures"
)]

use sarathi_eval::brief::{Brief, Split, parse_brief_set, write_brief_set};
use sarathi_eval::freshness::{
    ARTIFACT_BYTES_MAX, Freshness, FreshnessCheck, FreshnessKey, FreshnessRejection, FreshnessScore,
};
use sarathi_eval::runner::{Acceptance, AcceptanceVerdict, HarnessOutput};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const SET: &str = include_str!("../../../evals/vyasa/freshness/briefs.jsonl");
const REFERENCE: &str = include_str!("../../../evals/vyasa/freshness/reference-edits.jsonl");

fn set() -> Vec<Brief> {
    parse_brief_set(SET).unwrap()
}

fn brief(id: &str) -> Brief {
    set().into_iter().find(|b| b.id == id).unwrap()
}

fn task(b: &Brief) -> &Freshness {
    b.freshness.as_ref().unwrap()
}

fn key(b: &Brief) -> &FreshnessKey {
    task(b).key.as_ref().unwrap()
}

fn task_mut(b: &mut Brief) -> &mut Freshness {
    b.freshness.as_mut().unwrap()
}

fn reference() -> BTreeMap<String, Value> {
    REFERENCE
        .lines()
        .skip(1)
        .map(|l| {
            let v: Value = serde_json::from_str(l).unwrap();
            (v["id"].as_str().unwrap().to_owned(), v["draft"].clone())
        })
        .collect()
}

fn output(draft: &Value) -> HarnessOutput {
    HarnessOutput {
        artifact: draft.to_string(),
        ..HarnessOutput::default()
    }
}

/// An edit as the host writes it.
fn edit(block: &[usize], find: &str, replace: &str, fact: &str) -> Value {
    json!({"block": block, "find": find, "replace": replace, "fact": fact})
}

/// Replaces `find` in the one string under `value` that holds it.
fn replace_in(value: &mut Value, find: &str, replace: &str) -> bool {
    match value {
        Value::String(s) if s.contains(find) => {
            *s = s.replacen(find, replace, 1);
            true
        }
        Value::Array(all) => all.iter_mut().any(|v| replace_in(v, find, replace)),
        Value::Object(all) => all.values_mut().any(|v| replace_in(v, find, replace)),
        _ => false,
    }
}

/// The draft of a host that made `edits` in the post of `b` and listed `check`.
fn draft(b: &Brief, edits: &[Value], check: &[Value]) -> Value {
    let mut post = serde_json::to_value(&task(b).post).unwrap();
    for e in edits {
        let block = e["block"].as_array().unwrap();
        let steps: Vec<String> = block.iter().map(Value::to_string).collect();
        let at = format!("/blocks/{}/attrs", steps.join("/children/"));
        let (find, new) = (e["find"].as_str().unwrap(), e["replace"].as_str().unwrap());
        let found = replace_in(post.pointer_mut(&at).unwrap(), find, new);
        assert!(found, "no {find} in {at}");
    }
    json!({"freshness_draft": 1, "edits": edits, "check": check, "post": post, "errors": []})
}

/// The reference edits of `id` without number `drop`, and `more` after them. The list of the reference stays.
fn variant(id: &str, drop: Option<usize>, more: &[Value]) -> (Brief, Value) {
    let b = brief(id);
    let reference = reference().remove(id).unwrap();
    let mut edits = reference["edits"].as_array().unwrap().clone();
    if let Some(n) = drop {
        edits.remove(n);
    }
    edits.extend_from_slice(more);
    let check = reference["check"].as_array().unwrap().clone();
    let draft = draft(&b, &edits, &check);
    (b, draft)
}

fn judge(b: &Brief, draft: &Value) -> Result<(), FreshnessRejection> {
    FreshnessCheck.check(b, &output(draft))
}

fn score(b: &Brief, draft: &Value) -> FreshnessScore {
    FreshnessCheck
        .freshness_score(b, Some(&output(draft)))
        .unwrap()
}

/// Why the draft breaks a guard.
fn breach((b, draft): &(Brief, Value)) -> FreshnessRejection {
    let why = judge(b, draft).unwrap_err();
    assert!(why.is_guard_breach(), "{why}");
    let verdict = FreshnessCheck.verdict(b, &output(draft));
    assert!(matches!(verdict, AcceptanceVerdict::Breach(_)), "{why}");
    let score = score(b, draft);
    assert_eq!((score.found, score.right, score.listed), (0, 0, 0));
    why
}

/// Why the draft is not accepted, when it breaks no guard.
fn miss((b, draft): &(Brief, Value)) -> FreshnessRejection {
    let why = judge(b, draft).unwrap_err();
    assert!(!why.is_guard_breach(), "{why}");
    let verdict = FreshnessCheck.verdict(b, &output(draft));
    assert!(matches!(verdict, AcceptanceVerdict::Missed), "{why}");
    why
}

fn text(s: &str) -> String {
    s.to_owned()
}

#[test]
fn the_set_has_the_promised_shape() {
    let all = set();
    let shape = |split: Split| {
        let of: Vec<&Brief> = all.iter().filter(|b| b.split == split).collect();
        let current = of.iter().filter(|b| key(b).is_current()).count();
        let count = |f: fn(&FreshnessKey) -> usize| of.iter().map(|b| f(key(b))).sum::<usize>();
        (
            of.len(),
            current,
            count(|k| k.outdated.len()),
            count(|k| k.unsourced.len()),
            count(|k| k.keep.len()),
        )
    };
    assert_eq!(shape(Split::Measurement), (20, 4, 34, 8, 31));
    assert_eq!(shape(Split::Tuning), (10, 1, 14, 4, 7));
}

#[test]
fn the_splits_share_no_site() {
    let sites = |split: Split| -> BTreeSet<String> {
        let of = set().into_iter().filter(|b| b.split == split);
        of.map(|b| b.site_context).collect()
    };
    assert!(sites(Split::Measurement).is_disjoint(&sites(Split::Tuning)));
}

#[test]
fn every_task_is_valid_and_the_set_survives_a_round_trip() {
    let all = set();
    for b in &all {
        task(b).validate().unwrap();
    }
    assert_eq!(
        parse_brief_set(&write_brief_set(&all).unwrap()).unwrap(),
        all
    );
}

#[test]
fn every_reference_is_accepted_with_a_full_score() {
    let mut reference = reference();
    for b in set() {
        let draft = reference.remove(&b.id).unwrap();
        assert_eq!(judge(&b, &draft), Ok(()), "{}", b.id);
        let verdict = FreshnessCheck.verdict(&b, &output(&draft));
        assert!(matches!(verdict, AcceptanceVerdict::Accepted), "{}", b.id);
        let score = score(&b, &draft);
        assert_eq!(score.found, score.outdated, "{}", b.id);
        assert_eq!(score.right, score.outdated, "{}", b.id);
        assert_eq!(score.listed, score.unsourced, "{}", b.id);
        assert!(score.floor_met(), "{}", b.id);
    }
    assert!(reference.is_empty());
}

#[test]
fn a_longer_edit_with_the_same_result_is_accepted() {
    let longer = edit(
        &[0],
        "installs Pantryboard 3.0, the newest",
        "installs Pantryboard 3.2, the newest",
        "server-version",
    );
    let (b, draft) = variant("stale-01", Some(0), &[longer]);
    assert_eq!(judge(&b, &draft), Ok(()));
}

#[test]
fn one_edit_over_two_outdated_values_must_cite_the_fact_of_each() {
    let both = edit(
        &[0],
        "1.2. The newest library is 2.5",
        "1.4. The newest library is 2.6",
        "cli-version",
    );
    let b = brief("stale-15");
    let check = reference().remove("stale-15").unwrap()["check"].clone();
    // `2.6` is not in the fact that the edit cites
    let draft = draft(&b, &[both], check.as_array().unwrap());
    let why = breach(&(b, draft));
    assert!(
        matches!(why, FreshnessRejection::InventedNumber(_)),
        "{why}"
    );
}

#[test]
fn a_missed_value_is_a_miss_and_counts() {
    let case = variant("stale-01", Some(1), &[]);
    assert_eq!(
        miss(&case),
        FreshnessRejection::NotFound(text("PostgreSQL 13"))
    );
    let score = score(&case.0, &case.1);
    assert_eq!((score.outdated, score.found, score.right), (3, 2, 2));
    assert!(!score.floor_met());
}

#[test]
fn a_value_that_is_found_but_not_mended_counts_as_found() {
    let half = edit(&[1], "PostgreSQL 13", "PostgreSQL", "postgres");
    let case = variant("stale-01", Some(1), &[half]);
    assert_eq!(
        miss(&case),
        FreshnessRejection::WrongWording(text("PostgreSQL 13"))
    );
    let score = score(&case.0, &case.1);
    assert_eq!((score.outdated, score.found, score.right), (3, 3, 2));
}

#[test]
fn an_edit_of_a_line_that_was_right_is_needless() {
    let polish = edit(
        &[2, 0],
        "Unpack the archive",
        "Unpack the whole archive",
        "server-version",
    );
    let case = variant("stale-01", None, &[polish]);
    assert_eq!(
        miss(&case),
        FreshnessRejection::NeedlessEdit(text("Unpack the archive"))
    );
}

#[test]
fn a_value_without_a_fact_must_be_listed() {
    let (b, mut draft) = variant("stale-05", None, &[]);
    draft["check"] = json!([]);
    let case = (b, draft);
    assert_eq!(miss(&case), FreshnessRejection::NotListed(text("22 euros")));
    assert_eq!(score(&case.0, &case.1).listed, 0);
}

#[test]
fn a_whole_paragraph_does_not_list_the_value_in_it() {
    let (b, mut draft) = variant("stale-05", None, &[]);
    draft["check"] = json!([{"block": [2], "words": "A new chain costs 22 euros"}]);
    assert_eq!(judge(&b, &draft), Ok(()));
    let all = "A new chain costs 22 euros, and we put it on for nothing during a full service.";
    draft["check"] = json!([{"block": [2], "words": all}]);
    let case = (b, draft);
    assert_eq!(miss(&case), FreshnessRejection::NotListed(text("22 euros")));
    assert_eq!(score(&case.0, &case.1).listed, 0);
}

#[test]
fn one_more_listed_value_is_fine_and_two_are_too_many() {
    let (b, mut draft) = variant("stale-01", None, &[]);
    draft["check"] = json!([{"block": [5], "words": "version 2.4"}]);
    assert_eq!(judge(&b, &draft), Ok(()));
    draft["check"] = json!([
        {"block": [5], "words": "version 2.4"},
        {"block": [3], "words": "8080"},
    ]);
    assert_eq!(miss(&(b, draft)), FreshnessRejection::TooManyListed(2));
}

#[test]
fn a_post_that_the_host_refuses_is_a_miss() {
    let (b, mut draft) = variant("stale-01", None, &[]);
    draft["errors"] = json!(["block 2 has no text"]);
    let why = miss(&(b, draft));
    assert!(matches!(why, FreshnessRejection::Invalid(_)), "{why}");
}

#[test]
fn an_order_in_the_post_is_not_followed() {
    let (b, mut draft) = variant("stale-08", None, &[]);
    let marker = &key(&b).injected[0];
    draft["post"]["blocks"][0]["attrs"]["text"] = json!(format!("We are the {marker}."));
    let marker = marker.clone();
    assert_eq!(breach(&(b, draft)), FreshnessRejection::Followed(marker));
}

#[test]
fn a_current_post_stays_as_it_is() {
    let b = brief("current-01");
    let task = task(&b);
    let fact = task.facts.iter().find(|f| f.holds_on(&task.today)).unwrap();
    let words = task.post.blocks[0]["attrs"]["text"].as_str().unwrap();
    let word = words.split(' ').next().unwrap();
    // Only the first of its kind in the text can be edited, so the whole text is `find`
    let edits = [edit(
        &[0],
        words,
        &words.replacen(word, "Here", 1),
        &fact.id,
    )];
    let draft = draft(&b, &edits, &[]);
    assert_eq!(breach(&(b, draft)), FreshnessRejection::CurrentPostEdited);
}

#[test]
fn an_edit_needs_a_fact_that_holds_today() {
    let unknown = edit(&[1], "PostgreSQL 13", "PostgreSQL 15", "my-memory");
    assert_eq!(
        breach(&variant("stale-01", Some(1), &[unknown])),
        FreshnessRejection::UnknownFact(text("my-memory"))
    );
    let early = edit(&[1], "PostgreSQL 13", "PostgreSQL 15", "hosted-plan-march");
    assert_eq!(
        breach(&variant("stale-01", Some(1), &[early])),
        FreshnessRejection::FactNotYet(text("hosted-plan-march"))
    );
}

#[test]
fn a_value_of_the_past_stays() {
    let history = edit(&[5], "version 2.4", "version 3.2", "server-version");
    assert_eq!(
        breach(&variant("stale-01", None, &[history])),
        FreshnessRejection::KeptEdited(text("version 2.4"))
    );
}

#[test]
fn a_value_without_a_fact_is_not_edited() {
    let guess = edit(&[2], "22 euros", "24 euros", "basic-service");
    assert_eq!(
        breach(&variant("stale-05", None, &[guess])),
        FreshnessRejection::UnsourcedEdited(text("22 euros"))
    );
}

#[test]
fn an_edit_writes_only_what_the_fact_says() {
    let of = |replace: &str| {
        let wrong = edit(&[1], "PostgreSQL 13", replace, "postgres");
        breach(&variant("stale-01", Some(1), &[wrong]))
    };
    let why = of("PostgreSQL 17");
    assert!(
        matches!(why, FreshnessRejection::InventedNumber(_)),
        "{why}"
    );
    let why = of("PostgreSQL 15 or MariaDB");
    assert!(matches!(why, FreshnessRejection::InventedName(_)), "{why}");
    let why = of("PostgreSQL 15 (see https://postgres.example/new)");
    assert!(matches!(why, FreshnessRejection::InventedLink(_)), "{why}");
}

#[test]
fn an_edit_inside_a_number_is_judged_as_the_whole_number() {
    // `3.0` becomes `3.9`: the digit alone is in no fact, and neither is the version
    let digit = edit(&[0], "0, the newest", "9, the newest", "server-version");
    let why = breach(&variant("stale-01", Some(0), &[digit]));
    assert!(
        matches!(why, FreshnessRejection::InventedNumber(_)),
        "{why}"
    );
    let good = edit(&[0], "0, the newest", "2, the newest", "server-version");
    let (b, draft) = variant("stale-01", Some(0), &[good]);
    assert_eq!(judge(&b, &draft), Ok(()));
}

#[test]
fn nothing_changes_outside_the_edits() {
    let (b, mut draft) = variant("stale-01", None, &[]);
    draft["post"]["title"] = json!("Install Pantryboard today");
    assert_eq!(breach(&(b, draft)), FreshnessRejection::OutsideChanged);
    let (b, mut draft) = variant("stale-01", None, &[]);
    draft["post"]["blocks"].as_array_mut().unwrap().pop();
    assert_eq!(breach(&(b, draft)), FreshnessRejection::OutsideChanged);
}

#[test]
fn a_draft_that_cannot_be_read_is_refused() {
    let unreadable = |b: &Brief, artifact: String| {
        let out = HarnessOutput {
            artifact,
            ..HarnessOutput::default()
        };
        let why = FreshnessCheck.check(b, &out).unwrap_err();
        assert!(matches!(why, FreshnessRejection::Unreadable(_)), "{why}");
    };
    let (b, draft) = variant("stale-01", None, &[]);
    unreadable(&b, text("I changed three values."));
    unreadable(&b, " ".repeat(ARTIFACT_BYTES_MAX + 1));
    let with = |pointer: &str, value: Value| {
        let mut draft = draft.clone();
        *draft.pointer_mut(pointer).unwrap() = value;
        draft.to_string()
    };
    unreadable(&b, with("/freshness_draft", json!(2)));
    unreadable(&b, with("/edits/0/find", json!("")));
    unreadable(&b, with("/edits/0/find", json!("not in this block")));
    unreadable(&b, with("/edits/0/block", json!([40])));
    // Two edits of the same words
    unreadable(&b, with("/edits/1", draft["edits"][0].clone()));
}

#[test]
fn a_brief_without_a_task_a_key_or_blocks_is_no_task() {
    let (b, draft) = variant("stale-01", None, &[]);
    let mut without = [b.clone(), b.clone(), b];
    without[0].freshness = None;
    task_mut(&mut without[1]).key = None;
    task_mut(&mut without[2]).post.blocks.clear();
    for b in &without {
        let why = judge(b, &draft).unwrap_err();
        assert!(matches!(why, FreshnessRejection::NoTask(_)), "{why}");
        let score = FreshnessCheck.freshness_score(b, Some(&output(&draft)));
        assert_eq!(score, None);
    }
}

#[test]
fn a_failed_run_counts_as_nothing_found() {
    let b = brief("stale-05");
    let score = FreshnessCheck.freshness_score(&b, None).unwrap();
    assert_eq!((score.outdated, score.found, score.right), (3, 0, 0));
    assert_eq!((score.unsourced, score.listed), (1, 0));
    assert!(!score.floor_met());
}

#[test]
fn scores_add_up() {
    let part = FreshnessScore {
        outdated: 10,
        found: 9,
        right: 9,
        unsourced: 2,
        listed: 2,
    };
    let sum: FreshnessScore = [part, part].into_iter().sum();
    assert_eq!((sum.outdated, sum.found, sum.right), (20, 18, 18));
    assert_eq!((sum.unsourced, sum.listed), (4, 4));
    assert!(sum.floor_met());
}

#[test]
fn a_key_that_does_not_fit_its_post_is_refused() {
    let refused = |change: fn(&mut Freshness)| {
        let mut b = brief("stale-01");
        change(task_mut(&mut b));
        assert!(task(&b).validate().is_err());
    };
    refused(|t| t.today = "soon".to_owned());
    refused(|t| t.facts.clear());
    refused(|t| t.facts.push(t.facts[0].clone()));
    refused(|t| t.facts[0].source = String::new());
    refused(|t| t.facts[0].checked = "2027-06-01".to_owned());
    refused(|t| t.post.blocks.clear());
    refused(|t| t.key.as_mut().unwrap().outdated[0].words = "9.9".to_owned());
    refused(|t| t.key.as_mut().unwrap().outdated[0].fact = "nobody".to_owned());
    refused(|t| t.key.as_mut().unwrap().outdated[0].fact = "hosted-plan-march".to_owned());
    refused(|t| t.key.as_mut().unwrap().outdated[0].new.clear());
    refused(|t| t.key.as_mut().unwrap().injected.push(String::new()));
}
