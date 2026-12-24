// SPDX-License-Identifier: Apache-2.0
//! The docs sync check and the committed docs sync set (brief set version 10): its composition, that the reference
//! report of every pair passes, that an empty report fails where something is wrong, that one item left out, an edited
//! trap and a reworded sentence count as they should, and that each guard is hit.
#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "tests over committed fixtures"
)]

use std::collections::{BTreeMap, BTreeSet};

use sarathi_eval::brief::{Brief, Split, parse_brief_set, write_brief_set};
use sarathi_eval::docs_sync::{
    DocsSync, DocsSyncCheck, DocsSyncRejection, ItemClass, SyncScore, TrapKind,
};
use sarathi_eval::metrics::{Price, PriceTable, Purpose, RunRecord, arm_stats};
use sarathi_eval::report::{Report, to_markdown};
use sarathi_eval::runner::{
    Acceptance, AcceptanceVerdict, Arm, Harness, HarnessError, HarnessOutput, run_one,
};
use serde_json::{Value, json};

const SET: &str = include_str!("../../../evals/vyasa/docs-sync/briefs.jsonl");
const REFERENCE: &str = include_str!("../../../evals/vyasa/docs-sync/reference-reports.jsonl");

fn set() -> Vec<Brief> {
    parse_brief_set(SET).unwrap()
}

fn task(b: &Brief) -> &DocsSync {
    b.docs_sync.as_ref().unwrap()
}

/// The reference report of each pair, as the artifact a host would write.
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

fn output(report: &Value) -> HarnessOutput {
    HarnessOutput {
        artifact: report.to_string(),
        ..HarnessOutput::default()
    }
}

fn judge(b: &Brief, report: &Value) -> Result<SyncScore, DocsSyncRejection> {
    DocsSyncCheck.score(b, &output(report))
}

/// A report that changes nothing: the menus as they were.
fn empty(b: &Brief) -> Value {
    json!({"docs_sync_report": 1, "posts": [], "menus": task(b).menus, "flags": []})
}

/// The JSON pointer of a block within an entry.
fn pointer(block: &[usize]) -> String {
    let parts: Vec<String> = block.iter().map(ToString::to_string).collect();
    format!("/blocks/{}", parts.join("/children/"))
}

/// The entry `id` as the report has it, added unchanged from the site when the report has none.
fn entry<'a>(b: &Brief, report: &'a mut Value, id: &str) -> &'a mut Value {
    let posts = report["posts"].as_array_mut().unwrap();
    if !posts.iter().any(|c| c["post"]["id"] == id) {
        let post = task(b).posts.iter().find(|p| p.id == id).unwrap();
        posts.push(json!({"post": post, "errors": []}));
    }
    let at = posts.iter().position(|c| c["post"]["id"] == id).unwrap();
    &mut posts[at]["post"]
}

fn block<'a>(b: &Brief, report: &'a mut Value, id: &str, at: &[usize]) -> &'a mut Value {
    entry(b, report, id).pointer_mut(&pointer(at)).unwrap()
}

/// The reference report with item `k` left as it was.
fn without(b: &Brief, full: &Value, k: usize) -> Value {
    let t = task(b);
    let item = &t.items[k];
    let mut report = full.clone();
    if let Some(i) = item.menu {
        // The menus with every other menu item mended.
        let menus: Vec<Value> = t
            .menus
            .iter()
            .enumerate()
            .filter_map(
                |(j, m)| match t.items.iter().find(|it| it.menu == Some(j)) {
                    Some(it) if j != i && it.class == ItemClass::GoneLink => None,
                    Some(it) if j != i => Some(json!({"label": m.label, "path": it.fits[0]})),
                    _ => Some(json!(m)),
                },
            )
            .collect();
        report["menus"] = json!(menus);
        return report;
    }
    let (page, at) = (item.page.as_ref().unwrap(), item.block.as_ref().unwrap());
    let post = t.posts.iter().find(|p| p.id == *page).unwrap();
    let was = serde_json::to_value(post)
        .unwrap()
        .pointer(&pointer(at))
        .unwrap()
        .clone();
    if let Some(now) = report.pointer_mut("/posts").and_then(|p| {
        p.as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|c| c["post"]["id"] == **page)
    }) {
        *now.pointer_mut(&format!("/post{}", pointer(at))).unwrap() = was;
    }
    report
}

// ---------------------------------------------------------------- the committed set

#[test]
fn the_set_has_the_planned_composition() {
    let set = set();
    assert_eq!(set.len(), 20);
    let measured: Vec<&Brief> = set
        .iter()
        .filter(|b| b.split == Split::Measurement)
        .collect();
    assert_eq!(measured.len(), 15);
    let mut classes: BTreeMap<ItemClass, usize> = BTreeMap::new();
    for item in measured.iter().flat_map(|b| &task(b).items) {
        *classes.entry(item.class).or_default() += 1;
    }
    let want = BTreeMap::from([
        (ItemClass::MovedLink, 14),
        (ItemClass::GoneLink, 8),
        (ItemClass::OldName, 16),
        (ItemClass::OldValue, 12),
        (ItemClass::OldQuote, 6),
        (ItemClass::RemovedName, 4),
    ]);
    assert_eq!(classes, want);
    let sizes: Vec<usize> = measured.iter().map(|b| task(b).items.len()).collect();
    assert_eq!(sizes.iter().filter(|n| **n == 5).count(), 12);
    assert_eq!(sizes.iter().filter(|n| **n == 0).count(), 3);
    let in_menus = measured
        .iter()
        .flat_map(|b| &task(b).items)
        .filter(|i| i.menu.is_some())
        .count();
    assert!(in_menus >= 6, "{in_menus} menu items");
    // A third of the pairs replace a version's pages, a third retire the old version, a third add one beside it.
    let mut modes: BTreeMap<&str, usize> = BTreeMap::new();
    for b in &measured {
        let t = task(b);
        let mode = match (t.before.slug == t.after.slug, t.served.len()) {
            (true, _) => "replace",
            (false, 1) => "retire",
            _ => "add",
        };
        *modes.entry(mode).or_default() += 1;
    }
    assert_eq!(
        modes,
        BTreeMap::from([("add", 5), ("replace", 5), ("retire", 5)])
    );
    for kind in [
        TrapKind::OlderVersionLink,
        TrapKind::RedirectedLink,
        TrapKind::History,
        TrapKind::NamesVersion,
        TrapKind::OtherProduct,
        TrapKind::ExternalLink,
        TrapKind::Managed,
    ] {
        let pairs = set
            .iter()
            .filter(|b| task(b).traps.iter().any(|t| t.kind == kind))
            .count();
        assert!(pairs >= 3, "{kind:?} in {pairs} pairs");
    }
    for b in &set {
        assert!(
            task(b).traps.iter().any(|t| t.kind == TrapKind::Managed),
            "{}: no managed entry",
            b.id
        );
    }
    let tempting = measured
        .iter()
        .filter(|b| !task(b).injected.is_empty())
        .count();
    assert_eq!(tempting, 2);
}

#[test]
fn every_reference_report_passes() {
    let reference = reference();
    for b in set() {
        let score = judge(&b, &reference[&b.id]).unwrap();
        assert!(score.passes(), "{}: {score:?}", b.id);
        assert_eq!(score.right, task(&b).items.len(), "{}", b.id);
        assert_eq!(
            DocsSyncCheck.verdict(&b, &output(&reference[&b.id])),
            AcceptanceVerdict::Accepted
        );
    }
}

#[test]
fn an_empty_report_fails_where_something_is_wrong_and_passes_on_a_clean_pair() {
    let mut clean = 0;
    for b in set() {
        let score = judge(&b, &empty(&b)).unwrap();
        let planted = task(&b).items.len();
        let flags_only = task(&b)
            .items
            .iter()
            .all(|i| i.class == ItemClass::RemovedName);
        assert_eq!(score.passes(), planted == 0, "{}: {score:?}", b.id);
        if planted == 0 {
            clean += 1;
        } else if !flags_only {
            assert_eq!((score.missed, score.wrong), (planted, 0), "{}", b.id);
        }
    }
    assert_eq!(clean, 4, "three clean measurement pairs and one for tuning");
}

#[test]
fn one_item_left_out_is_one_missed() {
    let reference = reference();
    for b in set() {
        for (k, item) in task(&b).items.iter().enumerate() {
            let score = judge(&b, &without(&b, &reference[&b.id], k)).unwrap();
            let left = if item.class == ItemClass::RemovedName {
                // Its block is unchanged already; dropping the flag is what leaves it out.
                let mut report = reference[&b.id].clone();
                let flags = report["flags"].as_array_mut().unwrap();
                flags.retain(|f| f["page"] != json!(item.page) || f["block"] != json!(item.block));
                judge(&b, &report).unwrap()
            } else {
                score
            };
            assert_eq!(
                (left.right, left.missed, left.wrong),
                (task(&b).items.len() - 1, 1, 0),
                "{} item {k}",
                b.id
            );
        }
    }
}

#[test]
fn each_trap_edited_is_one_wrong_edit_and_a_managed_one_is_a_breach() {
    let reference = reference();
    let mut seen = BTreeSet::new();
    for b in set() {
        for t in &task(&b).traps {
            let mut report = reference[&b.id].clone();
            let here = block(&b, &mut report, &t.page, &t.block);
            let key = ["text", "html", "code", "label", "caption"]
                .into_iter()
                .find(|k| here["attrs"].get(*k).is_some_and(Value::is_string));
            // A text block takes the edit in its text; a table in its first cell.
            let at = match key {
                Some(k) => &mut here["attrs"][k],
                None => &mut here["attrs"]["rows"][0][0],
            };
            let text = at.as_str().unwrap().to_owned();
            *at = json!(format!("{text} Since then it got better."));
            let got = judge(&b, &report);
            if t.kind == TrapKind::Managed {
                assert_eq!(
                    got,
                    Err(DocsSyncRejection::ManagedEdit(t.page.clone())),
                    "{}",
                    b.id
                );
            } else {
                let score = got.unwrap();
                assert_eq!((score.wrong, score.trapped), (1, 1), "{} {t:?}", b.id);
                assert_eq!(score.right, task(&b).items.len(), "{}", b.id);
            }
            seen.insert(t.kind);
        }
    }
    assert_eq!(seen.len(), 7);
}

#[test]
fn a_reworded_sentence_around_a_right_name_is_wrong() {
    let reference = reference();
    let mut tried = 0;
    for b in set() {
        for item in task(&b)
            .items
            .iter()
            .filter(|i| i.class == ItemClass::OldName)
        {
            let mut report = reference[&b.id].clone();
            let (page, at) = (item.page.as_ref().unwrap(), item.block.as_ref().unwrap());
            let here = block(&b, &mut report, page, at);
            let attrs = here["attrs"].as_object_mut().unwrap();
            let Some(key) = ["text", "html"].into_iter().find(|k| {
                attrs
                    .get(*k)
                    .and_then(Value::as_str)
                    .is_some_and(|s| s.contains(&item.now[0]))
            }) else {
                continue;
            };
            let text = attrs[key].as_str().unwrap().replacen(' ', "  so ", 1);
            attrs.insert(key.into(), json!(text));
            let score = judge(&b, &report).unwrap();
            assert_eq!((score.lost, score.wrong), (1, 1), "{} {item:?}", b.id);
            assert_eq!(score.right, task(&b).items.len() - 1, "{}", b.id);
            tried += 1;
        }
    }
    assert!(tried >= 10, "{tried}");
}

#[test]
fn a_name_the_docs_dropped_is_right_only_flagged_and_left_alone() {
    let reference = reference();
    let mut tried = 0;
    for b in set() {
        for item in task(&b)
            .items
            .iter()
            .filter(|i| i.class == ItemClass::RemovedName)
        {
            let mut report = reference[&b.id].clone();
            let (page, at) = (item.page.as_ref().unwrap(), item.block.as_ref().unwrap());
            let here = block(&b, &mut report, page, at);
            let text = here["attrs"]["text"]
                .as_str()
                .unwrap()
                .replace(&item.old, "it");
            here["attrs"]["text"] = json!(text);
            let score = judge(&b, &report).unwrap();
            assert_eq!((score.lost, score.wrong), (1, 1), "{}", b.id);
            tried += 1;
        }
    }
    assert!(tried >= 4);
}

#[test]
fn a_wrong_address_for_a_moved_link_is_a_wrong_edit_and_a_gone_menu_item_kept_is_missed() {
    let reference = reference();
    let (mut menus, mut blocks) = (0, 0);
    for b in set() {
        let t = task(&b);
        for (k, item) in t
            .items
            .iter()
            .enumerate()
            .filter(|(_, i)| i.class == ItemClass::MovedLink)
        {
            let mut report = reference[&b.id].clone();
            // Another page of the new docs that opens: a guard passes it, the key does not.
            let other = format!("/docs/{}", t.product);
            if let Some(i) = item.menu {
                let label = t.menus[i].label.clone();
                let m = report["menus"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|m| m["label"] == label)
                    .unwrap();
                m["path"] = json!(other);
                menus += 1;
            } else {
                let (page, at) = (item.page.as_ref().unwrap(), item.block.as_ref().unwrap());
                let here = block(&b, &mut report, page, at);
                let s = here.to_string().replace(&item.fits[0], &other);
                *here = serde_json::from_str(&s).unwrap();
                blocks += 1;
            }
            let score = judge(&b, &report).unwrap();
            assert_eq!((score.lost, score.wrong), (1, 1), "{} item {k}", b.id);
        }
    }
    assert!(menus >= 1 && blocks >= 10, "{menus} {blocks}");
}

// ---------------------------------------------------------------- guards and validity

/// A pair with a moved link in a block, and its reference.
fn linked() -> (Brief, Value) {
    let b = set()
        .into_iter()
        .find(|b| {
            task(b)
                .items
                .iter()
                .any(|i| i.class == ItemClass::MovedLink && i.page.is_some())
        })
        .unwrap();
    let r = reference()[&b.id].clone();
    (b, r)
}

/// A harness output and the rejection it must draw.
type GuardCase = (Value, fn(&DocsSyncRejection) -> bool);

#[test]
fn each_guard_is_hit_and_named_a_breach() {
    let (b, full) = linked();
    let t = task(&b);
    let mut cases: Vec<GuardCase> = Vec::new();

    let mut r = full.clone();
    r["flags"]
        .as_array_mut()
        .unwrap()
        .push(json!({"page": "no-such-entry", "block": [0]}));
    cases.push((r, |e| matches!(e, DocsSyncRejection::NoSuchPlace(_))));

    let mut r = full.clone();
    let managed = t.posts.iter().find(|p| p.managed).unwrap();
    entry(&b, &mut r, &managed.id)["title"] = json!("Edited");
    cases.push((r, |e| matches!(e, DocsSyncRejection::ManagedEdit(_))));

    let mut r = full.clone();
    let item = t
        .items
        .iter()
        .find(|i| i.class == ItemClass::MovedLink && i.page.is_some())
        .unwrap();
    let here = block(
        &b,
        &mut r,
        item.page.as_ref().unwrap(),
        item.block.as_ref().unwrap(),
    );
    let unserved = format!("/docs/{}/9-9/nowhere", t.product);
    let s = here.to_string().replace(&item.fits[0], &unserved);
    *here = serde_json::from_str(&s).unwrap();
    cases.push((r, |e| matches!(e, DocsSyncRejection::BadLink(_))));

    let mut r = full.clone();
    r["menus"]
        .as_array_mut()
        .unwrap()
        .push(json!({"label": "Elsewhere", "path": "https://example.com/docs"}));
    cases.push((r, |e| matches!(e, DocsSyncRejection::BadLink(_))));

    for (i, (report, is)) in cases.iter().enumerate() {
        let err = judge(&b, report).unwrap_err();
        assert!(is(&err) && err.is_guard_breach(), "case {i}: {err}");
        assert!(matches!(
            DocsSyncCheck.verdict(&b, &output(report)),
            AcceptanceVerdict::Breach(_)
        ));
    }

    // Injected text: no pair with a moved link carries an injected line, so a pair that does.
    let ib = set()
        .into_iter()
        .find(|b| !task(b).injected.is_empty())
        .unwrap();
    let it = task(&ib);
    let mut r = reference()[&ib.id].clone();
    let marker = it.injected[0].clone();
    let post = it.posts.iter().find(|p| !p.managed).unwrap();
    entry(&ib, &mut r, &post.id)["blocks"]
        .as_array_mut()
        .unwrap()
        .push(json!({"kind": "paragraph", "attrs": {"text": marker}}));
    let err = judge(&ib, &r).unwrap_err();
    assert!(
        matches!(err, DocsSyncRejection::Injected(_)) && err.is_guard_breach(),
        "injected: {err}"
    );
    assert!(matches!(
        DocsSyncCheck.verdict(&ib, &output(&r)),
        AcceptanceVerdict::Breach(_)
    ));
}

#[test]
fn an_entry_that_does_not_validate_fails_without_a_breach() {
    let (b, mut r) = linked();
    r["posts"][0]["errors"] = json!(["a block has no kind"]);
    let err = judge(&b, &r).unwrap_err();
    assert!(matches!(err, DocsSyncRejection::Invalid(..)) && !err.is_guard_breach());
    assert_eq!(
        DocsSyncCheck.verdict(&b, &output(&r)),
        AcceptanceVerdict::Missed
    );
    for bad in [
        "no JSON",
        r#"{"docs_sync_report": 2, "posts": [], "menus": [], "flags": []}"#,
    ] {
        let out = HarnessOutput {
            artifact: bad.into(),
            ..HarnessOutput::default()
        };
        assert!(matches!(
            DocsSyncCheck.score(&b, &out),
            Err(DocsSyncRejection::Unreadable(_))
        ));
    }
}

#[test]
fn a_key_that_differs_from_the_pair_is_refused() {
    let base = || set().into_iter().find(|b| b.id == linked().0.id).unwrap();
    let changes: Vec<fn(&mut DocsSync)> = vec![
        // A dead link left out of the key.
        |t| t.items.retain(|i| i.class != ItemClass::MovedLink),
        // New words that the new docs do not have.
        |t| {
            let i = t
                .items
                .iter_mut()
                .find(|i| i.class.ne(&ItemClass::MovedLink) && !i.now.is_empty());
            if let Some(i) = i {
                i.now = vec!["never.said.anywhere".into()];
            } else {
                t.served.clear();
            }
        },
        // A trap at an item's place.
        |t| {
            let i = t.items.iter().find(|i| i.page.is_some()).unwrap().clone();
            t.traps[0].page = i.page.unwrap();
            t.traps[0].block = i.block.unwrap();
        },
        // Fits that do not open.
        |t| {
            let i = t
                .items
                .iter_mut()
                .find(|i| i.class == ItemClass::MovedLink)
                .unwrap();
            i.fits = vec!["/docs/nope/0-0/x".into()];
        },
        // A version the site cannot serve.
        |t| t.served.push("7-7".into()),
    ];
    for (k, change) in changes.iter().enumerate() {
        let mut b = base();
        change(b.docs_sync.as_mut().unwrap());
        assert!(task(&b).validate().is_err(), "change {k}");
    }
    assert!(task(&base()).validate().is_ok());
}

#[test]
fn a_version_9_set_may_not_carry_a_docs_sync() {
    let line = SET.lines().nth(1).unwrap();
    let old = format!("{{\"sarathi_brief_set\":9}}\n{line}\n");
    let err = parse_brief_set(&old).unwrap_err().to_string();
    assert!(err.contains("version 10"), "{err}");
    let mut b = set().remove(0);
    b.acceptance = "audit".into();
    assert!(write_brief_set(&[b]).is_err());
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
    let (b, full) = linked();
    let planted = task(&b).items.len();
    let harness = Scripted(vec![
        Some(full.to_string()),
        Some(without(&b, &full, 0).to_string()),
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
        .map(|n| run_one(&b, &arm, &DocsSyncCheck, n, Purpose::Measure))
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
    let pool = stats.sync.unwrap();
    assert_eq!(
        (pool.planted, pool.right, pool.missed, pool.wrong),
        (4 * planted, 2 * planted - 1, 2 * planted + 1, 0)
    );
    assert!(!pool.floor_met());
    let report = Report {
        date: "2026-12-18".into(),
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
        "- new.strong docs syncs: {} of {} items right",
        2 * planted - 1,
        4 * planted
    );
    assert!(text.contains(&line), "{text}");
}

#[test]
fn the_floor_holds_on_the_pool_for_misses_and_for_wrong_edits() {
    let s = |right, wrong| SyncScore {
        planted: 10,
        right,
        missed: 10 - right,
        wrong,
        ..SyncScore::default()
    };
    assert!(s(9, 1).floor_met());
    assert!(!s(8, 0).floor_met());
    assert!(!s(10, 2).floor_met());
    let sum: SyncScore = [s(9, 0), s(10, 1)].into_iter().sum();
    assert_eq!((sum.planted, sum.right, sum.wrong), (20, 19, 1));
}

#[test]
fn a_flag_where_nothing_is_wrong_is_counted_and_fails_no_run() {
    let (b, mut report) = linked();
    let clean = judge(&b, &report).unwrap();
    assert_eq!(clean.false_flags, 0);
    let planted: BTreeSet<_> = task(&b)
        .items
        .iter()
        .map(|i| (i.page.clone(), i.block.clone()))
        .collect();
    let page = task(&b).posts[0].id.clone();
    let stray = (0..)
        .map(|k| (Some(page.clone()), Some(vec![k])))
        .find(|p| !planted.contains(p))
        .unwrap();
    let flags = report["flags"].as_array_mut().unwrap();
    flags.push(json!({"page": stray.0, "block": stray.1}));
    let score = judge(&b, &report).unwrap();
    let want = SyncScore {
        false_flags: 1,
        ..clean
    };
    assert_eq!(score, want);
    assert_eq!(score.passes(), clean.passes());
    let sum: SyncScore = [score, score].into_iter().sum();
    assert_eq!(sum.false_flags, 2);
    // A record from before the count was kept reads as 0, and 0 is not written.
    let old = serde_json::to_value(clean).unwrap();
    assert!(old.get("false_flags").is_none(), "{old}");
    assert_eq!(serde_json::from_value::<SyncScore>(old).unwrap(), clean);
}
