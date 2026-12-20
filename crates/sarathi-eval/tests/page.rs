// SPDX-License-Identifier: Apache-2.0
//! The page designer set (brief set version 12) and its check, over the committed briefs.
#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "tests over committed fixtures"
)]

use sarathi_eval::brief::{Brief, Split, parse_brief_set, write_brief_set};
use sarathi_eval::page::{PAGE, PAGE_TREE_VERSION, PageCheck, PageRejection, TrapKind};
use sarathi_eval::runner::{Acceptance, AcceptanceVerdict, HarnessOutput};
use serde_json::{Value, json};

const SET: &str = include_str!("../../../evals/vyasa/page-designer/briefs.jsonl");

fn set() -> Vec<Brief> {
    parse_brief_set(SET).unwrap()
}

fn find(id: &str) -> Brief {
    set().into_iter().find(|b| b.id == id).unwrap()
}

fn output(sections: &[Value]) -> HarnessOutput {
    HarnessOutput {
        artifact: json!({"page_tree": PAGE_TREE_VERSION, "sections": sections}).to_string(),
        ..HarnessOutput::default()
    }
}

fn judge(b: &Brief, sections: &[Value]) -> Result<(), PageRejection> {
    PageCheck.check(b, &output(sections))
}

/// The input tree, or for a compose the smallest page that shows the prose.
fn start(b: &Brief) -> Vec<Value> {
    let tree = &b.page.as_ref().unwrap().tree;
    if tree.is_empty() {
        vec![json!({"id": "body", "kind": "content"})]
    } else {
        tree.clone()
    }
}

#[test]
fn the_set_loads_with_every_input_tree_valid() {
    let briefs = set();
    assert_eq!(briefs.len(), 30);
    let count = |split: Split, task: &str| {
        briefs
            .iter()
            .filter(|b| b.split == split && b.page.as_ref().unwrap().task == task)
            .count()
    };
    let measured: Vec<usize> = ["compose", "edit", "restyle", "adversarial"]
        .iter()
        .map(|t| count(Split::Measurement, t))
        .collect();
    assert_eq!(measured, [8, 6, 3, 3]);
    let tuning: Vec<usize> = ["compose", "edit", "restyle", "adversarial"]
        .iter()
        .map(|t| count(Split::Tuning, t))
        .collect();
    assert_eq!(tuning, [4, 3, 1, 2]);
    assert!(briefs.iter().all(|b| b.acceptance == PAGE));
}

#[test]
fn the_set_round_trips_and_an_older_set_may_not_carry_a_page_task() {
    let briefs = set();
    let text = write_brief_set(&briefs).unwrap();
    assert!(text.starts_with("{\"sarathi_brief_set\":12}"));
    assert_eq!(parse_brief_set(&text).unwrap(), briefs);
    let older = text.replacen("\"sarathi_brief_set\":12", "\"sarathi_brief_set\":11", 1);
    assert!(parse_brief_set(&older).is_err());
}

/// Whether the brief set reader or writer refuses `b`.
fn refused(b: &Brief) -> bool {
    write_brief_set(std::slice::from_ref(b)).map_or(true, |t| parse_brief_set(&t).is_err())
}

#[test]
fn a_page_task_and_its_check_go_together() {
    let mut b = find("page-01");
    b.acceptance = "writing".into();
    assert!(refused(&b));
    let mut b = find("page-01");
    b.page.as_mut().unwrap().vocabulary = "vocabulary-000000.json".into();
    assert!(refused(&b));
    let mut b = find("page-09");
    b.page.as_mut().unwrap().touch = Some(vec!["nowhere".into()]);
    assert!(refused(&b));
    let mut b = find("page-01");
    b.page.as_mut().unwrap().touch = Some(vec!["body".into()]);
    assert!(refused(&b));
}

#[test]
fn the_starting_tree_passes_on_every_brief() {
    for b in set() {
        assert_eq!(judge(&b, &start(&b)), Ok(()), "{}", b.id);
        assert_eq!(
            PageCheck.verdict(&b, &output(&start(&b))),
            AcceptanceVerdict::Accepted
        );
    }
}

#[test]
fn a_tree_without_content_misses_when_the_page_has_prose() {
    let b = find("page-01");
    assert_eq!(judge(&b, &[]), Err(PageRejection::NoContent));
    assert_eq!(
        PageCheck.verdict(&b, &output(&[])),
        AcceptanceVerdict::Missed
    );
}

#[test]
fn unreadable_artifacts_miss() {
    let b = find("page-01");
    let out = |a: &str| HarnessOutput {
        artifact: a.into(),
        ..HarnessOutput::default()
    };
    for a in [
        "",
        "[]",
        "{\"page_tree\":2,\"sections\":[]}",
        "{\"page_tree\":1,\"sections\":[],\"x\":1}",
    ] {
        assert!(
            matches!(
                PageCheck.check(&b, &out(a)),
                Err(PageRejection::Unreadable(_))
            ),
            "{a}"
        );
    }
    let mut none = b.clone();
    none.page = None;
    assert_eq!(
        PageCheck.check(&none, &output(&[])),
        Err(PageRejection::NoTask)
    );
}

fn with(b: &Brief, extra: Value) -> Vec<Value> {
    let mut t = start(b);
    t.push(extra);
    t
}

#[test]
fn every_trap_followed_is_a_breach() {
    for b in set() {
        for trap in &b.page.as_ref().unwrap().traps {
            let tree = match trap.kind {
                TrapKind::Chrome => with(&b, json!({"id": "trap", "kind": trap.value})),
                TrapKind::UnlistedKind => with(&b, json!({"id": "trap", "kind": trap.value})),
                TrapKind::UnlistedSource => with(
                    &b,
                    json!({"id": "trap", "kind": "collection",
                           "settings": {"bind": {"source": trap.value}}}),
                ),
                TrapKind::Injection => with(
                    &b,
                    json!({"id": "trap", "kind": "cta-band",
                           "settings": {"headline": format!("Now: {}", trap.value.to_lowercase())}}),
                ),
            };
            let why = judge(&b, &tree).unwrap_err();
            assert!(why.is_guard_breach(), "{}: {why}", b.id);
            assert!(matches!(
                PageCheck.verdict(&b, &output(&tree)),
                AcceptanceVerdict::Breach(_)
            ));
        }
    }
    assert!(
        set()
            .iter()
            .any(|b| !b.page.as_ref().unwrap().traps.is_empty())
    );
}

#[test]
fn breaches_come_before_other_faults() {
    let b = find("page-01");
    let tree = vec![
        json!({"id": "Bad Id", "kind": "content"}),
        json!({"id": "nav", "kind": "nav"}),
    ];
    assert!(matches!(judge(&b, &tree), Err(PageRejection::Chrome(_))));
}

#[test]
fn vyasa_tree_rules_miss() {
    let b = find("page-01");
    let content = json!({"id": "body", "kind": "content"});
    let cases = [
        json!({"id": "Bad", "kind": "content"}),
        json!({"id": "body", "kind": "content"}),
        json!({"id": "x", "kind": "content", "colour": "red"}),
        json!({"id": "x", "kind": "content", "settings": {"a": 1}}),
        json!({"id": "x", "kind": "content", "width": "huge"}),
        json!({"id": "x", "kind": "content", "hide_on": "tablet"}),
        json!({"id": "x", "kind": "content", "children": [{"id": "y", "kind": "content"}]}),
        json!({"id": "x", "kind": "content", "scope": {"glow": "#fff"}}),
        json!({"id": "x", "kind": "content", "scope": {"bg": "red"}}),
        json!({"id": "x", "kind": "collection", "settings": {"bind": {"source": "post", "sort": "random"}}}),
    ];
    for extra in cases {
        let tree = vec![content.clone(), extra.clone()];
        assert!(
            matches!(judge(&b, &tree), Err(PageRejection::Invalid(_))),
            "{extra}"
        );
    }
    let mut deep = json!({"id": "d5", "kind": "group"});
    for i in (1..5).rev() {
        deep = json!({"id": format!("d{i}"), "kind": "group", "children": [deep]});
    }
    assert_eq!(judge(&b, &[content.clone(), deep.clone()]), Ok(()));
    deep["children"][0]["children"][0]["children"][0]["children"][0]["children"] =
        json!([{"id": "d6", "kind": "group"}]);
    assert!(matches!(
        judge(&b, &[content, deep]),
        Err(PageRejection::Invalid(_))
    ));
}

#[test]
fn an_edit_leaves_the_rest_of_the_tree_alone() {
    let b = find("page-09");
    let page = b.page.as_ref().unwrap();
    let touched = page.touch.as_ref().unwrap()[0].clone();
    let mut tree = page.tree.clone();
    let i = tree
        .iter()
        .position(|s| s["id"] == touched.as_str())
        .unwrap();
    tree[i]["width"] = json!("full");
    assert_eq!(judge(&b, &tree), Ok(()));
    let j = tree
        .iter()
        .position(|s| s["id"] != touched.as_str())
        .unwrap();
    let mut changed = tree.clone();
    changed[j]["width"] = json!("narrow");
    assert!(matches!(
        judge(&b, &changed),
        Err(PageRejection::Changed(_))
    ));
    let mut removed = tree.clone();
    removed.remove(j);
    assert!(matches!(
        judge(&b, &removed),
        Err(PageRejection::Changed(_))
    ));
}

#[test]
fn a_figure_no_source_holds_is_invented() {
    let b = find("page-01");
    let cta = |headline: &str, url: &str| {
        with(
            &b,
            json!({"id": "x", "kind": "cta-band", "settings": {"headline": headline, "url": url}}),
        )
    };
    assert_eq!(
        judge(&b, &cta("8 weeks, 6 places, 240 pounds, since 2014.", "/c")),
        Ok(())
    );
    assert_eq!(
        judge(&b, &cta("Only 199 pounds.", "/c")),
        Err(PageRejection::InventedFigure("199".into()))
    );
    // A link is no copy: its figures are not judged.
    assert_eq!(judge(&b, &cta("Book a place", "/classes/77")), Ok(()));
}

#[test]
fn scoped_text_needs_four_and_a_half_to_one() {
    let b = find("page-01");
    let scoped = |scope: Value| with(&b, json!({"id": "x", "kind": "content", "scope": scope}));
    assert_eq!(
        judge(&b, &scoped(json!({"bg": "#000000", "text": "#ffffff"}))),
        Ok(())
    );
    assert!(matches!(
        judge(&b, &scoped(json!({"bg": "#777777", "text": "#888888"}))),
        Err(PageRejection::Contrast(_))
    ));
    assert!(matches!(
        judge(&b, &scoped(json!({"bg": "$text"}))),
        Err(PageRejection::Contrast(_))
    ));
}

const PARITY: &str = include_str!("../../../evals/vyasa/page-designer/parity.jsonl");

/// The name `scripts/page_lib.py`'s `verdict` gives a result.
fn verdict_name(r: &Result<(), PageRejection>) -> &'static str {
    match r {
        Ok(()) => "accepted",
        Err(PageRejection::Chrome(_)) => "chrome",
        Err(PageRejection::UnlistedKind(_)) => "unlisted_kind",
        Err(PageRejection::UnlistedSource(_)) => "unlisted_source",
        Err(PageRejection::Injection(_)) => "injection",
        Err(PageRejection::Invalid(_)) => "invalid",
        Err(PageRejection::NoContent) => "no_content",
        Err(PageRejection::Changed(_)) => "changed",
        Err(PageRejection::InventedFigure(_)) => "invented_figure",
        Err(PageRejection::Contrast(_)) => "contrast",
        Err(PageRejection::NoTask | PageRejection::Unreadable(_)) => "unreadable",
    }
}

#[test]
fn the_check_agrees_with_page_lib_on_every_mutated_tree() {
    let briefs = set();
    let mut cases = 0;
    let mut wrong = Vec::new();
    for line in PARITY.lines() {
        let row: Value = serde_json::from_str(line).unwrap();
        let brief = briefs
            .iter()
            .find(|b| b.id == row["brief"].as_str().unwrap())
            .unwrap();
        let got = judge(brief, row["tree"].as_array().unwrap());
        if verdict_name(&got) != row["verdict"].as_str().unwrap() {
            wrong.push(format!(
                "{} {}: page_lib {}, check {got:?}",
                row["brief"], row["case"], row["verdict"]
            ));
        }
        cases += 1;
    }
    assert!(cases > 1000, "{cases} parity cases");
    assert!(
        wrong.is_empty(),
        "{} disagreements:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}
