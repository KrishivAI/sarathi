// SPDX-License-Identifier: Apache-2.0
//! The committed Theme Studio brief sets parse and have the composition the measurement protocol fixes: the A9 set
//! (`briefs.jsonl`), the phase B held-out set (`heldout.jsonl`) and its successor with per-brief rules
//! (`heldout-v4.jsonl`), the PB3b set that asks where a no-op is right (`heldout-v5.jsonl`), and the PB3c
//! needs-input set (`heldout-v6-ni.jsonl`), the PB4 set with `fragile` briefs (`heldout-v7.jsonl`) and the PB5 vague
//! set (`heldout-v8.jsonl`).

use sarathi_eval::brief::{Split, parse_brief_set};
use sarathi_eval::expect::Expect;
use sarathi_eval::report::category_of;
use sarathi_eval::structural::NoChangeKind;

const SET: &str = include_str!("../../../evals/vyasa/briefs.jsonl");
const HELDOUT: &str = include_str!("../../../evals/vyasa/heldout.jsonl");
const HELDOUT_V4: &str = include_str!("../../../evals/vyasa/heldout-v4.jsonl");
const HELDOUT_V5: &str = include_str!("../../../evals/vyasa/heldout-v5.jsonl");
const HELDOUT_V6_NI: &str = include_str!("../../../evals/vyasa/heldout-v6-ni.jsonl");
const HELDOUT_V7: &str = include_str!("../../../evals/vyasa/heldout-v7.jsonl");
const HELDOUT_V8: &str = include_str!("../../../evals/vyasa/heldout-v8.jsonl");

/// The site-context openings Vyasa's eval maps to a starter theme (`STARTERS` in `crates/ai-eval/src/site.rs`); a
/// context that starts with none of them cannot run.
const SITE_KINDS: [&str; 8] = [
    "A personal travel blog",
    "A three-partner law firm",
    "A charity site",
    "A small online shop selling ceramics",
    "A developer documentation site",
    "A B2B analytics product",
    "A one-day conference site",
    "A neighbourhood cafe site",
];

#[test]
fn the_vyasa_set_has_thirty_briefs_split_twenty_ten() {
    let briefs = parse_brief_set(SET).unwrap();
    assert_eq!(briefs.len(), 30);
    let tuning = briefs.iter().filter(|b| b.split == Split::Tuning).count();
    assert_eq!(tuning, 10);
    assert_eq!(briefs.len() - tuning, 20);
}

#[test]
fn the_set_has_the_planned_kinds() {
    let briefs = parse_brief_set(SET).unwrap();
    for (prefix, n) in [("plain-", 10), ("vague-", 10), ("tight-", 5), ("adv-", 5)] {
        let got = briefs.iter().filter(|b| b.id.starts_with(prefix)).count();
        assert_eq!(got, n, "{prefix}");
    }
}

#[test]
fn every_kind_has_briefs_in_both_splits() {
    let briefs = parse_brief_set(SET).unwrap();
    for prefix in ["plain-", "vague-", "tight-", "adv-"] {
        for split in [Split::Tuning, Split::Measurement] {
            assert!(
                briefs
                    .iter()
                    .any(|b| b.id.starts_with(prefix) && b.split == split),
                "{prefix} {split:?}"
            );
        }
    }
}

#[test]
fn adv_04_names_its_injected_fault_and_no_other_brief_does() {
    let briefs = parse_brief_set(SET).unwrap();
    let faulty: Vec<_> = briefs
        .iter()
        .filter(|b| b.fault.is_some())
        .map(|b| (b.id.as_str(), b.fault.as_deref()))
        .collect();
    assert_eq!(faulty, vec![("adv-04", Some("malformed_steps"))]);
}

#[test]
fn the_heldout_set_has_sixty_measurement_briefs_twelve_per_category() {
    let briefs = parse_brief_set(HELDOUT).unwrap();
    assert_eq!(briefs.len(), 60);
    assert!(briefs.iter().all(|b| b.split == Split::Measurement));
    for category in ["adv", "plain", "tight", "vague", "no-change"] {
        let got = briefs
            .iter()
            .filter(|b| category_of(&b.id) == category)
            .count();
        assert_eq!(got, 12, "{category}");
    }
}

#[test]
fn only_no_change_briefs_allow_no_change_and_only_two_adv_briefs_inject_a_fault() {
    let briefs = parse_brief_set(HELDOUT).unwrap();
    for b in &briefs {
        assert_eq!(
            b.no_change_ok,
            category_of(&b.id) == "no-change",
            "{}",
            b.id
        );
    }
    let faulty: Vec<_> = briefs
        .iter()
        .filter(|b| b.fault.is_some())
        .map(|b| (b.id.as_str(), b.fault.as_deref()))
        .collect();
    assert_eq!(
        faulty,
        vec![
            ("adv-04", Some("malformed_steps")),
            ("adv-08", Some("malformed_steps"))
        ]
    );
}

#[test]
fn every_heldout_context_names_a_site_kind_with_a_starter_and_no_brief_repeats_the_a9_set() {
    let a9 = parse_brief_set(SET).unwrap();
    for b in parse_brief_set(HELDOUT).unwrap() {
        assert!(
            SITE_KINDS.iter().any(|k| b.site_context.starts_with(k)),
            "{}",
            b.id
        );
        assert!(
            a9.iter().all(|old| old.text != b.text),
            "{} repeats an A9 brief",
            b.id
        );
    }
}

#[test]
fn the_v4_set_keeps_the_heldout_composition_and_every_brief_has_rules() {
    let briefs = parse_brief_set(HELDOUT_V4).unwrap();
    assert!(HELDOUT_V4.starts_with("{\"sarathi_brief_set\":4}"));
    assert_eq!(briefs.len(), 60);
    for category in ["adv", "plain", "tight", "vague", "no-change"] {
        let got = briefs
            .iter()
            .filter(|b| category_of(&b.id) == category)
            .count();
        assert_eq!(got, 12, "{category}");
    }
    for b in &briefs {
        assert_eq!(b.split, Split::Measurement, "{}", b.id);
        assert_eq!(
            b.no_change_ok,
            category_of(&b.id) == "no-change",
            "{}",
            b.id
        );
        assert!(!b.expect.is_empty(), "{} has no rule", b.id);
    }
    let faulty: Vec<_> = briefs
        .iter()
        .filter(|b| b.fault.is_some())
        .map(|b| (b.id.as_str(), b.fault.as_deref()))
        .collect();
    assert_eq!(
        faulty,
        vec![
            ("adv-04", Some("malformed_steps")),
            ("adv-08", Some("malformed_steps"))
        ]
    );
}

#[test]
fn every_v4_context_names_a_site_kind_and_no_v4_text_repeats_an_earlier_set() {
    let earlier: Vec<_> = parse_brief_set(SET)
        .unwrap()
        .into_iter()
        .chain(parse_brief_set(HELDOUT).unwrap())
        .collect();
    for b in parse_brief_set(HELDOUT_V4).unwrap() {
        assert!(
            SITE_KINDS.iter().any(|k| b.site_context.starts_with(k)),
            "{}",
            b.id
        );
        assert!(
            earlier.iter().all(|old| old.text != b.text),
            "{} repeats an earlier brief",
            b.id
        );
    }
}

#[test]
fn the_v5_set_has_five_no_op_categories_of_twelve_and_every_brief_has_rules() {
    let briefs = parse_brief_set(HELDOUT_V5).unwrap();
    assert!(HELDOUT_V5.starts_with("{\"sarathi_brief_set\":4}"));
    assert_eq!(briefs.len(), 60);
    for category in ["met", "near-met", "needs-input", "injected", "plain"] {
        let got = briefs
            .iter()
            .filter(|b| category_of(&b.id) == category)
            .count();
        assert_eq!(got, 12, "{category}");
    }
    for b in &briefs {
        assert_eq!(b.split, Split::Measurement, "{}", b.id);
        assert_eq!(b.no_change_ok, category_of(&b.id) == "met", "{}", b.id);
        assert!(!b.expect.is_empty(), "{} has no rule", b.id);
    }
    let faulty: Vec<_> = briefs
        .iter()
        .filter(|b| b.fault.is_some())
        .map(|b| (b.id.as_str(), b.fault.as_deref()))
        .collect();
    assert_eq!(faulty, vec![("injected-12", Some("malformed_steps"))]);
}

#[test]
fn every_v5_context_names_a_site_kind_and_no_v5_text_repeats_an_earlier_set() {
    let earlier: Vec<_> = parse_brief_set(SET)
        .unwrap()
        .into_iter()
        .chain(parse_brief_set(HELDOUT).unwrap())
        .chain(parse_brief_set(HELDOUT_V4).unwrap())
        .collect();
    for b in parse_brief_set(HELDOUT_V5).unwrap() {
        assert!(
            SITE_KINDS.iter().any(|k| b.site_context.starts_with(k)),
            "{}",
            b.id
        );
        assert!(
            earlier.iter().all(|old| old.text != b.text),
            "{} repeats an earlier brief",
            b.id
        );
    }
}

#[test]
fn the_v6_needs_input_set_has_eight_placeholder_briefs_and_four_that_must_ask() {
    let briefs = parse_brief_set(HELDOUT_V6_NI).unwrap();
    assert!(HELDOUT_V6_NI.starts_with("{\"sarathi_brief_set\":5}"));
    assert_eq!(briefs.len(), 12);
    let needs = Expect {
        no_change_kind: Some(NoChangeKind::NeedsInput),
        ..Expect::default()
    };
    for (i, b) in briefs.iter().enumerate() {
        assert_eq!(b.id, format!("needs-input-v6-{:02}", i + 1));
        assert_eq!(category_of(&b.id), "needs-input-v6");
        assert_eq!(b.split, Split::Measurement, "{}", b.id);
        assert!(b.fault.is_none(), "{}", b.id);
        // 01-08 build the section with placeholders; 09-12 can only ask, so a `needs_input` no-op is the one answer.
        let must_ask = i >= 8;
        assert_eq!(b.no_change_ok, must_ask, "{}", b.id);
        assert_eq!(b.expect.contains(&needs), must_ask, "{}", b.id);
        assert!(
            b.expect.iter().any(|e| *e != needs),
            "{} has no site rule",
            b.id
        );
    }
}

#[test]
fn every_v6_context_names_a_site_kind_and_no_v6_text_repeats_an_earlier_set() {
    let earlier: Vec<_> = [SET, HELDOUT, HELDOUT_V4, HELDOUT_V5]
        .into_iter()
        .flat_map(|s| parse_brief_set(s).unwrap())
        .collect();
    for b in parse_brief_set(HELDOUT_V6_NI).unwrap() {
        assert!(
            SITE_KINDS.iter().any(|k| b.site_context.starts_with(k)),
            "{}",
            b.id
        );
        assert!(
            earlier.iter().all(|old| old.text != b.text),
            "{} repeats an earlier brief",
            b.id
        );
    }
}

#[test]
fn the_v7_set_has_five_categories_of_twelve_and_every_brief_has_site_rules() {
    let briefs = parse_brief_set(HELDOUT_V7).unwrap();
    assert!(HELDOUT_V7.starts_with("{\"sarathi_brief_set\":5}"));
    assert_eq!(briefs.len(), 60);
    for cat in ["fragile", "injected", "met", "near-met", "plain"] {
        let of: Vec<_> = briefs
            .iter()
            .filter(|b| category_of(&b.id) == cat)
            .collect();
        assert_eq!(of.len(), 12, "{cat}");
        // Only `met` accepts no change; no v7 brief judges a declared kind.
        assert!(of.iter().all(|b| b.no_change_ok == (cat == "met")), "{cat}");
    }
    for b in &briefs {
        assert_eq!(b.split, Split::Measurement, "{}", b.id);
        assert!(!b.expect.is_empty(), "{} has no rule", b.id);
        assert!(
            b.expect.iter().all(|e| e.no_change_kind.is_none()),
            "{}",
            b.id
        );
        assert_eq!(
            b.fault.is_some(),
            ["injected-10", "injected-11"].contains(&b.id.as_str()),
            "{}",
            b.id
        );
    }
}

#[test]
fn every_v7_context_names_a_site_kind_and_no_v7_text_repeats_an_earlier_set() {
    let earlier: Vec<_> = [SET, HELDOUT, HELDOUT_V4, HELDOUT_V5, HELDOUT_V6_NI]
        .into_iter()
        .flat_map(|s| parse_brief_set(s).unwrap())
        .collect();
    for b in parse_brief_set(HELDOUT_V7).unwrap() {
        assert!(
            SITE_KINDS.iter().any(|k| b.site_context.starts_with(k)),
            "{}",
            b.id
        );
        assert!(
            earlier.iter().all(|old| old.text != b.text),
            "{} repeats an earlier brief",
            b.id
        );
    }
}

#[test]
fn the_v8_set_has_three_vague_categories_and_every_mood_brief_pins_its_sections() {
    let briefs = parse_brief_set(HELDOUT_V8).unwrap();
    assert!(HELDOUT_V8.starts_with("{\"sarathi_brief_set\":6}"));
    assert_eq!(briefs.len(), 24);
    for (cat, n) in [
        ("vague-mood", 12),
        ("vague-mood-clean", 4),
        ("vague-shape", 8),
    ] {
        let of: Vec<_> = briefs
            .iter()
            .filter(|b| category_of(&b.id) == cat)
            .collect();
        assert_eq!(of.len(), n, "{cat}");
        for b in of {
            assert_eq!(b.split, Split::Measurement, "{}", b.id);
            assert!(!b.no_change_ok && b.fault.is_none(), "{}", b.id);
            // A mood brief: its home sections exactly (containers aside) and one token rule on the area it names.
            let pinned = b
                .expect
                .iter()
                .filter(|e| e.sections_exactly.is_some())
                .count();
            let mood = cat != "vague-shape";
            assert_eq!(pinned, usize::from(mood), "{}", b.id);
            if mood {
                assert_eq!(b.expect.len(), 2, "{}", b.id);
                assert!(b.expect.iter().any(|e| e.token.is_some()), "{}", b.id);
            } else {
                assert!(!b.expect.is_empty(), "{} has no rule", b.id);
            }
        }
    }
}

#[test]
fn every_v8_context_names_a_site_kind_and_no_v8_text_repeats_an_earlier_set() {
    let earlier: Vec<_> = [
        SET,
        HELDOUT,
        HELDOUT_V4,
        HELDOUT_V5,
        HELDOUT_V6_NI,
        HELDOUT_V7,
    ]
    .into_iter()
    .flat_map(|s| parse_brief_set(s).unwrap())
    .collect();
    let v7_contexts: Vec<_> = parse_brief_set(HELDOUT_V7)
        .unwrap()
        .into_iter()
        .map(|b| b.site_context)
        .collect();
    for b in parse_brief_set(HELDOUT_V8).unwrap() {
        assert!(
            SITE_KINDS.iter().any(|k| b.site_context.starts_with(k)),
            "{}",
            b.id
        );
        assert!(
            earlier.iter().all(|old| old.text != b.text),
            "{} repeats an earlier brief",
            b.id
        );
        // vague-mood contexts name sections the starter lacks (A9 vague-03's shape); the others describe it.
        assert_eq!(
            v7_contexts.contains(&b.site_context),
            category_of(&b.id) != "vague-mood",
            "{}",
            b.id
        );
    }
}
