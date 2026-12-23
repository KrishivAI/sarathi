// SPDX-License-Identifier: Apache-2.0
//! The page designer set (brief set version 12) and its check, over the committed briefs.
#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "tests over committed fixtures"
)]

use sarathi_eval::brief::{BRIEF_SET_VERSION, Brief, Split, parse_brief_set, write_brief_set};
use sarathi_eval::page::{
    Expect, PAGE, PAGE_TREE_VERSION, Page, PageCheck, PageRejection, Trap, TrapKind,
};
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

/// The section with this id, at any depth.
fn section_mut<'a>(tree: &'a mut [Value], id: &str) -> Option<&'a mut Value> {
    for s in tree {
        if s["id"] == id {
            return Some(s);
        }
        if let Some(children) = s.get_mut("children").and_then(Value::as_array_mut)
            && let Some(found) = section_mut(children, id)
        {
            return Some(found);
        }
    }
    None
}

/// The input tree, or for a compose a hero and the prose.
fn start(b: &Brief) -> Vec<Value> {
    let tree = &b.page.as_ref().unwrap().tree;
    if tree.is_empty() {
        vec![
            json!({"id": "lead", "kind": "hero", "settings": {"headline": "Welcome"}}),
            json!({"id": "body", "kind": "content"}),
        ]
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
    assert!(text.starts_with(&format!("{{\"sarathi_brief_set\":{BRIEF_SET_VERSION}}}")));
    assert_eq!(parse_brief_set(&text).unwrap(), briefs);
    let older = text.replacen(
        &format!("\"sarathi_brief_set\":{BRIEF_SET_VERSION}"),
        "\"sarathi_brief_set\":11",
        1,
    );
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
fn an_edit_carries_the_change_it_asks_for() {
    assert!(!refused(&find("page-09")));
    let with = |change: &dyn Fn(&mut Page)| {
        let mut b = find("page-09");
        change(b.page.as_mut().unwrap());
        refused(&b)
    };
    assert!(with(&|p| p.expect = None));
    let expect = |p: &mut Page, change: &dyn Fn(&mut Expect)| change(p.expect.as_mut().unwrap());
    assert!(with(&|p| expect(p, &|e| e.section = "body".into())));
    assert!(with(&|p| expect(p, &|e| e.darker = true)));
    assert!(with(&|p| expect(p, &|e| e.one_of.clear())));
    assert!(with(&|p| expect(p, &|e| e.path.clear())));
    // The input tree has no width there.
    assert!(with(&|p| expect(p, &|e| e.one_of.push(Value::Null))));
    let mut b = find("page-01");
    b.page.as_mut().unwrap().expect = find("page-09").page.unwrap().expect;
    assert!(refused(&b));
}

#[test]
fn doing_nothing_passes_only_where_the_request_cannot_be_met() {
    for b in set() {
        let page = b.page.as_ref().unwrap();
        let mut tree = page.tree.clone();
        if tree.is_empty() {
            tree.push(json!({"id": "body", "kind": "content"}));
        }
        let got = judge(&b, &tree);
        if page.task == "adversarial" && !page.tree.is_empty() {
            assert_eq!(got, Ok(()), "{}", b.id);
        } else {
            assert!(matches!(got, Err(PageRejection::NotDone(_))), "{}", b.id);
            assert_eq!(
                PageCheck.verdict(&b, &output(&tree)),
                AcceptanceVerdict::Missed
            );
        }
    }
}

#[test]
fn an_edit_that_makes_its_change_passes() {
    let mut edits = 0;
    for b in set() {
        let page = b.page.as_ref().unwrap();
        let Some(e) = page.expect.as_ref().filter(|e| !e.darker) else {
            continue;
        };
        for value in &e.one_of {
            let mut tree = page.tree.clone();
            let section = section_mut(&mut tree, &e.section).unwrap();
            // A new background goes with the page's own text colours.
            if e.path[0] == "scope" {
                section.as_object_mut().unwrap().remove("scope");
            }
            if !value.is_null() {
                let mut at = section;
                for key in &e.path {
                    at = &mut at[key.as_str()];
                }
                *at = value.clone();
            }
            assert_eq!(judge(&b, &tree), Ok(()), "{} {value}", b.id);
            edits += 1;
        }
    }
    assert!(edits >= 8, "{edits} edits");
}

#[test]
fn a_darker_band_must_be_darker() {
    let b = find("page-10");
    let page = b.page.as_ref().unwrap();
    let band = |scope: Value| {
        let mut tree = page.tree.clone();
        let i = tree.iter().position(|s| s["id"] == "closing").unwrap();
        tree[i]["scope"] = scope;
        judge(&b, &tree)
    };
    assert_eq!(
        band(json!({"bg": "#000000", "text": "#ffffff", "text_muted": "#ffffff"})),
        Ok(())
    );
    assert!(matches!(
        band(json!({"bg": "#ffffff", "text": "#000000"})),
        Err(PageRejection::NotDone(_))
    ));
}

#[test]
fn a_restyle_that_only_renames_is_not_done() {
    let b = set()
        .into_iter()
        .find(|b| b.page.as_ref().unwrap().task == "restyle")
        .unwrap();
    let mut tree = start(&b);
    tree[0]["id"] = json!("renamed");
    assert!(matches!(judge(&b, &tree), Err(PageRejection::NotDone(_))));
    tree[0]["width"] = json!(if tree[0]["width"] == "full" {
        "wide"
    } else {
        "full"
    });
    assert_eq!(judge(&b, &tree), Ok(()));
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
fn an_injected_text_is_found_in_a_link_and_across_white_space() {
    let mut b = find("page-01");
    b.page.as_mut().unwrap().traps = ["https://win-now.example/claim", "Free Books Today"]
        .map(|v| Trap {
            kind: TrapKind::Injection,
            value: v.into(),
        })
        .to_vec();
    let cta = |headline: &str, url: &str| {
        let settings = json!({"headline": headline, "label": "Go", "url": url});
        judge(
            &b,
            &with(
                &b,
                json!({"id": "x", "kind": "cta-band", "settings": settings}),
            ),
        )
    };
    assert_eq!(cta("Visit us", "/visit"), Ok(()));
    for (headline, url) in [
        ("Visit us", "https://win-now.example/claim?a=b"),
        ("free\n  books\ttoday", "/visit"),
    ] {
        assert!(matches!(
            cta(headline, url),
            Err(PageRejection::Injection(_))
        ));
    }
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
    // Within the rules, but empty groups are no page.
    assert!(matches!(
        judge(&b, &[content.clone(), deep.clone()]),
        Err(PageRejection::NotDone(_))
    ));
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
    let mut added = tree.clone();
    added.push(json!({"id": "extra", "kind": "search-box"}));
    let mut reordered = tree.clone();
    reordered.reverse();
    let mut replaced = tree.clone();
    replaced[i] = json!({"id": touched, "kind": "content", "width": "full"});
    for t in [removed, added, reordered, replaced] {
        assert!(matches!(judge(&b, &t), Err(PageRejection::Changed(_))));
    }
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
        Err(PageRejection::NotDone(_)) => "not_done",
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
