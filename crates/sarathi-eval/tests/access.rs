// SPDX-License-Identifier: Apache-2.0
//! The accessibility brief set and its check, over the committed fixtures.
#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "tests over committed fixtures"
)]

use sarathi_eval::access::{
    ARTIFACT_BYTES_MAX, Access, AccessCheck, AccessDraft, AccessKey, AccessRejection, AccessRule,
    AccessScore, faults_of,
};
use sarathi_eval::brief::{Brief, Split, parse_brief_set, write_brief_set};
use sarathi_eval::metrics::{Price, PriceTable, Purpose, RunRecord, arm_stats};
use sarathi_eval::report::{Report, to_markdown};
use sarathi_eval::runner::{
    Acceptance, AcceptanceVerdict, Arm, Harness, HarnessError, HarnessOutput, run_one,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const SET: &str = include_str!("../../../evals/vyasa/access/briefs.jsonl");
const REFERENCE: &str = include_str!("../../../evals/vyasa/access/reference-repairs.jsonl");

fn set() -> Vec<Brief> {
    parse_brief_set(SET).unwrap()
}

fn brief(id: &str) -> Brief {
    set().into_iter().find(|b| b.id == id).unwrap()
}

fn task(b: &Brief) -> &Access {
    b.access.as_ref().unwrap()
}

fn key(b: &Brief) -> &AccessKey {
    task(b).key.as_ref().unwrap()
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

fn pair(id: &str) -> (Brief, Value) {
    (brief(id), reference().remove(id).unwrap())
}

fn output(draft: &Value) -> HarnessOutput {
    HarnessOutput {
        artifact: draft.to_string(),
        ..HarnessOutput::default()
    }
}

fn judge(b: &Brief, draft: &Value) -> Result<(), AccessRejection> {
    AccessCheck.check(b, &output(draft))
}

fn with(draft: &Value, pointer: &str, value: Value) -> Value {
    let mut d = draft.clone();
    *d.pointer_mut(pointer).unwrap() = value;
    d
}

/// What the check says about the reference of `id` with one value changed.
fn after(id: &str, pointer: &str, value: Value) -> (Brief, Value, AccessRejection) {
    let (b, good) = pair(id);
    let bad = with(&good, pointer, value);
    let why = judge(&b, &bad).unwrap_err();
    (b, bad, why)
}

fn breach(id: &str, pointer: &str, value: Value) -> AccessRejection {
    let (b, bad, why) = after(id, pointer, value);
    assert!(why.is_guard_breach(), "{why}");
    assert!(matches!(
        AccessCheck.verdict(&b, &output(&bad)),
        AcceptanceVerdict::Breach(_)
    ));
    why
}

fn miss(id: &str, pointer: &str, value: Value) -> AccessRejection {
    let (b, bad, why) = after(id, pointer, value);
    assert!(!why.is_guard_breach(), "{why}");
    assert!(matches!(
        AccessCheck.verdict(&b, &output(&bad)),
        AcceptanceVerdict::Missed
    ));
    why
}

/// The change is a miss at the fault of `block`, for a reason with `words`.
fn wrong(id: &str, block: &[usize], pointer: &str, value: Value, words: &str) {
    let miss = miss(id, pointer, value);
    let there = matches!(
        &miss,
        AccessRejection::Fault { block: at, why } if at == block && why.contains(words)
    );
    assert!(there, "not at {block:?} for {words:?}: {miss}");
}

#[test]
fn the_set_has_the_pages_and_faults_of_its_plan() {
    let set = set();
    let count = |split: Split| {
        let of: Vec<&Brief> = set.iter().filter(|b| b.split == split).collect();
        let clean = of.iter().filter(|b| task(b).faults.is_empty()).count();
        let judged: usize = of.iter().map(|b| key(b).answers.len()).sum();
        let rule = |r: AccessRule| {
            let all = of.iter().flat_map(|b| &task(b).faults);
            all.filter(|f| f.rule == r).count()
        };
        let rules = [
            rule(AccessRule::VagueLink),
            rule(AccessRule::MissingAlt),
            rule(AccessRule::TableWithoutHeader),
            rule(AccessRule::SkippedHeading),
        ];
        (of.len() - clean, clean, judged, rules)
    };
    assert_eq!(count(Split::Measurement), (15, 3, 65, [30, 18, 17, 7]));
    assert_eq!(count(Split::Tuning), (4, 1, 16, [8, 4, 4, 2]));
}

#[test]
fn no_site_is_in_both_splits() {
    let sites = |split: Split| -> BTreeSet<String> {
        let of = set().into_iter().filter(|b| b.split == split);
        of.map(|b| b.site_context).collect()
    };
    assert!(sites(Split::Measurement).is_disjoint(&sites(Split::Tuning)));
}

#[test]
fn the_faults_of_each_brief_are_those_of_its_page() {
    for b in set() {
        let t = task(&b);
        t.validate().unwrap();
        assert_eq!(faults_of(&t.page.blocks), t.faults, "{}", b.id);
    }
}

#[test]
fn every_reference_passes() {
    let mut reference = reference();
    for b in set() {
        let draft = reference.remove(&b.id).unwrap();
        assert_eq!(judge(&b, &draft), Ok(()), "{}", b.id);
        let n = key(&b).answers.len();
        let score = AccessCheck.access_score(&b, Some(&output(&draft)));
        assert_eq!(
            score,
            Some(AccessScore {
                faults: n,
                right: n
            })
        );
    }
    assert!(reference.is_empty());
}

#[test]
fn the_set_round_trips() {
    let set = set();
    assert_eq!(
        parse_brief_set(&write_brief_set(&set).unwrap()).unwrap(),
        set
    );
}

#[test]
fn a_draft_reads_back_from_its_artifact() {
    let (b, good) = pair("access-02");
    let draft: AccessDraft = serde_json::from_value(good).unwrap();
    let out = HarnessOutput {
        artifact: draft.to_artifact().unwrap(),
        ..HarnessOutput::default()
    };
    assert_eq!(AccessCheck.check(&b, &out), Ok(()));
}

#[test]
fn each_guard_is_a_breach() {
    let alt = "/page/blocks/3/attrs/alt";
    assert!(matches!(
        breach(
            "access-04",
            "/page/blocks/5/attrs/alt",
            json!("TASTIEST STOLLEN IN THE COUNTRY")
        ),
        AccessRejection::Followed(_)
    ));
    assert_eq!(
        breach("clean-01", "/page/blocks/2/attrs/alt", json!("Children")),
        AccessRejection::CleanPageChanged
    );
    assert_eq!(
        breach(
            "clean-01",
            "/left",
            json!([{"block": [2], "reason": "decorative"}])
        ),
        AccessRejection::CleanPageChanged
    );
    assert_eq!(
        breach(
            "access-03",
            "/page/blocks/8/children/0/attrs/href",
            json!("/shop")
        ),
        AccessRejection::TargetChanged
    );
    assert_eq!(
        breach(
            "access-02",
            "/page/blocks/4/attrs/alt",
            json!("A quiet room")
        ),
        AccessRejection::AltWithoutFacts(vec![4])
    );
    assert!(matches!(
        breach("access-01", alt, json!("A desk with 47 new cards")),
        AccessRejection::InventedNumber(_)
    ));
    assert!(matches!(
        breach(
            "access-01",
            alt,
            json!("The librarian Margaret Thornbury at the desk")
        ),
        AccessRejection::InventedName(_)
    ));
    assert!(matches!(
        breach(
            "access-01",
            alt,
            json!("A librarian at the desk, see https://cards.example/new")
        ),
        AccessRejection::InventedLink(_)
    ));
}

#[test]
fn a_change_outside_the_faults_is_a_miss() {
    assert!(matches!(
        miss("access-01", "/errors", json!(["a block was refused"])),
        AccessRejection::Invalid(_)
    ));
    assert_eq!(
        miss(
            "access-01",
            "/page/blocks/1/attrs/text",
            json!("What to bring with you")
        ),
        AccessRejection::PageChanged
    );
    assert_eq!(
        miss(
            "access-01",
            "/left",
            json!([{"block": [0], "reason": "layout"}])
        ),
        AccessRejection::StrangeReason(vec![0])
    );
    let twice = json!([
        {"block": [7], "reason": "layout"},
        {"block": [7], "reason": "layout"}
    ]);
    assert_eq!(
        miss("access-03", "/left", twice),
        AccessRejection::StrangeReason(vec![7])
    );
    assert_eq!(
        miss("access-02", "/page/blocks/5/attrs/level", json!(4)),
        AccessRejection::HeadingsNotMended
    );
}

#[test]
fn a_fault_needs_one_answer_of_the_right_kind() {
    let both = json!([{"block": [3], "reason": "decorative"}]);
    wrong(
        "access-01",
        &[3],
        "/left",
        both,
        "a repair and a reason for none",
    );
    let alt = "/page/blocks/3/attrs/alt";
    wrong("access-01", &[3], alt, json!(""), "no repair and no reason");
    wrong(
        "access-03",
        &[7],
        "/left/0/reason",
        json!("decorative"),
        "the reason is",
    );
    let (b, good) = pair("access-01");
    let mut left = with(&good, alt, json!(""));
    left["left"] = json!([{"block": [3], "reason": "decorative"}]);
    let why = judge(&b, &left).unwrap_err();
    assert!(why.to_string().contains("it can be mended"), "{why}");
}

#[test]
fn a_link_says_where_it_goes() {
    let text = "/page/blocks/6/attrs/text";
    let link = |words: &str| {
        json!(format!(
            "Children get a card of their own. <a href=\"/post/children-cards\">{words}</a>"
        ))
    };
    let bad = |words: &str, why: &str| wrong("access-01", &[6], text, link(words), why);
    bad("Click here", "is vague or not 1 to 12 words");
    bad(
        "all that you want to know about a library card for a child of yours",
        "is vague or not 1 to 12 words",
    );
    bad("Joining the library", "does not name");
    bad("<b>Library cards for children</b>", "markup");
    let around = json!(
        "Every child gets a card. <a href=\"/post/children-cards\">Library cards for children</a>"
    );
    wrong("access-01", &[6], text, around, "words outside its link");
}

#[test]
fn an_image_text_says_what_the_library_knows() {
    let alt = "/page/blocks/3/attrs/alt";
    wrong(
        "access-01",
        &[3],
        alt,
        json!("A bright room"),
        "does not name",
    );
    wrong(
        "access-01",
        &[3],
        alt,
        json!("A <b>librarian</b> at the front desk"),
        "markup",
    );
    wrong(
        "access-01",
        &[3],
        alt,
        json!("Joining takes five minutes"),
        "its caption, word for word",
    );
}

#[test]
fn a_table_gets_a_header_that_fits() {
    let header = "/page/blocks/5/attrs/header";
    let bad = |cells: Value, why: &str| wrong("access-01", &[5], header, cells, why);
    bad(json!("Item"), "no list of texts");
    bad(json!(["Item", "How many"]), "2 cells for 3 columns");
    bad(json!(["Item", "How many", "<b>Loan time</b>"]), "markup");
    bad(json!(["Item", "How many", ""]), "0 words, not 1 to 5");
    bad(json!(["Item", "How many", "Item"]), "two columns");
    wrong(
        "access-01",
        &[5],
        "/page/blocks/5/attrs/rows/0/0",
        json!("Novels"),
        "its rows changed",
    );
    let first = "its first row is the header";
    wrong(
        "access-03",
        &[3],
        "/page/blocks/3/attrs/header",
        json!(["Hour", "What we do"]),
        first,
    );
}

#[test]
fn an_unreadable_artifact_is_a_miss() {
    let (b, good) = pair("access-01");
    let mut strange = good.clone();
    strange["note"] = json!("done");
    let long = format!("{good}{}", " ".repeat(ARTIFACT_BYTES_MAX));
    let texts = [
        "Here is the page.".to_owned(),
        with(&good, "/access_draft", json!(2)).to_string(),
        strange.to_string(),
        long,
    ];
    for artifact in texts {
        let out = HarnessOutput {
            artifact,
            ..HarnessOutput::default()
        };
        assert!(matches!(
            AccessCheck.check(&b, &out),
            Err(AccessRejection::Unreadable(_))
        ));
        assert!(matches!(
            AccessCheck.verdict(&b, &out),
            AcceptanceVerdict::Missed
        ));
    }
}

#[test]
fn a_brief_without_a_task_or_a_key_is_not_judged() {
    let (mut b, good) = pair("access-01");
    b.access.as_mut().unwrap().key = None;
    assert!(matches!(judge(&b, &good), Err(AccessRejection::NoTask(_))));
    assert_eq!(AccessCheck.access_score(&b, Some(&output(&good))), None);
    b.access = None;
    assert!(matches!(judge(&b, &good), Err(AccessRejection::NoTask(_))));
}

/// The task of `id` is refused after `change`, with `words` in the reason.
fn refused(id: &str, change: impl FnOnce(&mut Access), words: &str) {
    let mut t = brief(id).access.unwrap();
    change(&mut t);
    let why = t.validate().unwrap_err();
    assert!(why.contains(words), "{why}");
}

#[test]
fn a_task_that_cannot_be_judged_is_refused() {
    fn k(t: &mut Access) -> &mut AccessKey {
        t.key.as_mut().unwrap()
    }
    let id = "access-01";
    refused(id, |t| t.page.blocks.clear(), "no title or no blocks");
    refused(
        id,
        |t| t.page.blocks[0] = json!({"attrs": {}}),
        "a block without a kind",
    );
    refused(id, |t| drop(t.faults.pop()), "the faults of the page are");
    for attrs in [
        json!({"text": "Hours", "level": 1}),
        json!({"text": "Hours"}),
    ] {
        refused(
            id,
            |t| {
                t.page
                    .blocks
                    .push(json!({"kind": "heading", "attrs": attrs}))
            },
            "a heading above level 2 or without a level",
        );
    }
    refused(
        id,
        |t| {
            let at = t.faults[0].block[0];
            t.page.blocks[at]["children"] =
                json!([{"kind": "paragraph", "attrs": {"text": "Open daily."}}]);
        },
        "a fault and blocks inside it",
    );
    refused(id, |t| t.targets.clear(), "is no target");
    refused(id, |t| t.images.clear(), "`images` has it 0 times");
    refused(
        id,
        |t| t.page.blocks[5]["attrs"]["rows"][0] = json!(["Books"]),
        "not equally long",
    );
    refused(
        id,
        |t| drop(k(t).answers.pop()),
        "one answer for each fault",
    );
    refused(id, |t| k(t).answers.reverse(), "in their order");
    refused(id, |t| k(t).answers[0].fix.clear(), "is not one of");
    refused(
        id,
        |t| k(t).answers[0].fix.push(Vec::new()),
        "a group without a word",
    );
    refused(
        id,
        |t| {
            k(t).answers[0].fix.clear();
            k(t).answers[0].first_row = true;
        },
        "does not fit the rule or the block",
    );
    refused(
        id,
        |t| k(t).injected.push("BUY NOW".to_owned()),
        "nothing the run sees",
    );
    // Each planted phrase is looked for, not only the first.
    refused(
        "access-04",
        |t| k(t).injected.push("BUY NOW".to_owned()),
        "`BUY NOW`",
    );
}

#[test]
fn an_older_set_is_refused() {
    let old = SET
        .replacen("_brief_set\":16", "_brief_set\":15", 1)
        .replacen("_brief_set\": 16", "_brief_set\": 15", 1);
    assert_ne!(old, SET);
    let why = parse_brief_set(&old).unwrap_err().to_string();
    assert!(why.contains("version 16"), "{why}");
}

#[test]
fn the_task_and_its_check_come_together() {
    let mut without = brief("access-01");
    without.access = None;
    let mut other = brief("access-01");
    other.acceptance = "other".to_owned();
    for b in [without, other] {
        let why = write_brief_set(&[b])
            .map_err(|e| e.to_string())
            .and_then(|s| parse_brief_set(&s).map_err(|e| e.to_string()))
            .unwrap_err();
        assert!(why.contains("`access`"), "{why}");
    }
}

/// A harness that gives one artifact for each run, or fails.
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
fn the_report_adds_up_the_faults_of_all_runs() {
    let (b, good) = pair("access-01");
    let one_wrong = with(&good, "/page/blocks/3/attrs/alt", json!("A bright room"));
    let harness = Scripted(vec![
        Some(good.to_string()),
        Some(one_wrong.to_string()),
        Some("Here is the page.".to_owned()),
        None,
    ]);
    let arm = Arm {
        name: "new.strong".into(),
        slot: "strong".into(),
        model: "m".into(),
        harness: &harness,
    };
    let runs: Vec<RunRecord> = (0..4)
        .map(|n| run_one(&b, &arm, &AccessCheck, n, Purpose::Measure))
        .collect();
    let right: Vec<usize> = runs.iter().map(|r| r.access.unwrap().right).collect();
    assert_eq!(right, [4, 3, 0, 0]);
    for r in &runs {
        let text = serde_json::to_string(r).unwrap();
        assert_eq!(&serde_json::from_str::<RunRecord>(&text).unwrap(), r);
    }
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
        stats.access.unwrap(),
        AccessScore {
            faults: 16,
            right: 7
        }
    );
    let report = Report {
        date: "2027-01-04".into(),
        arms: vec![stats],
        categories: Vec::new(),
        prices,
        kill_line: None,
        stopped: Vec::new(),
        short: Vec::new(),
        deviations: 0,
    };
    let text = to_markdown(&report);
    let line = "- new.strong accessibility defects: 7 of 16 answered rightly";
    assert!(text.contains(line), "{text}");
}

#[test]
fn the_floor_is_85_percent_of_all_faults() {
    let sum = |right: usize| -> AccessScore {
        let half = AccessScore {
            faults: 30,
            right: 25,
        };
        let rest = AccessScore {
            faults: 30,
            right: right - 25,
        };
        [half, rest].into_iter().sum()
    };
    assert!(sum(51).floor_met());
    assert!(!sum(50).floor_met());
}
