// SPDX-License-Identifier: Apache-2.0
//! The committed Theme Studio run configuration parses with its three slots and caps, broken configurations are
//! refused, and a budgeted run stops a slot at its cap while the other slots run on.

use sarathi_eval::brief::{Brief, Split, parse_brief_set};
use sarathi_eval::config::{
    CappedRunError, ConfigError, RunConfig, run_within_caps, spent_by_slot,
};
use sarathi_eval::metrics::{Purpose, TokenUsage};
use sarathi_eval::runner::{
    Acceptance, AcceptanceVerdict, Arm, Harness, HarnessError, HarnessOutput,
};

const A9: &str = include_str!("../../../evals/vyasa/a9-run.json");
const SET: &str = include_str!("../../../evals/vyasa/briefs.jsonl");
const NIGHTLY: &str = include_str!("../../../evals/vyasa/nightly-run.json");
const HELDOUT: &str = include_str!("../../../evals/vyasa/heldout.jsonl");

#[test]
fn the_committed_configuration_has_three_slots_within_the_total_cap() {
    let c = RunConfig::from_json(A9).unwrap();
    assert_eq!(c.runs, 3);
    assert_eq!(c.harnesses, ["old", "new"]);
    let slots: Vec<(&str, &str, u64, bool)> = c
        .slots
        .iter()
        .map(|s| (s.slot.as_str(), s.model.as_str(), s.cap_usd, s.native_tools))
        .collect();
    assert_eq!(
        slots,
        [
            ("strong", "claude-sonnet-5-5", 170, true),
            ("cheap-tools", "gpt-5-mini", 20, true),
            ("fallback-no-tools", "gemini-2.5-flash", 20, false),
        ]
    );
    assert_eq!(c.total_cap_usd, 210);
    // Every brief of the set allows every configured slot, so the whole set can run on every arm.
    for b in parse_brief_set(SET).unwrap() {
        for s in &c.slots {
            assert!(
                b.allowed_models.contains(&s.slot),
                "{} does not allow {}",
                b.id,
                s.slot
            );
        }
    }
    // Every model is priced, and the strong model's cache writes are priced above its input.
    let prices = c.price_table();
    assert_eq!(prices.models.len(), 3);
    let strong = prices.models["claude-sonnet-5-5"];
    assert!(strong.cache_write.is_some_and(|w| w > strong.input));
}

#[test]
fn the_nightly_configuration_runs_the_cheap_model_once_per_held_out_brief_under_three_dollars() {
    let c = RunConfig::from_json(NIGHTLY).unwrap();
    assert_eq!(c.runs, 1);
    assert_eq!(c.harnesses, ["old", "new"]);
    // ai-eval judges the slot `strong`; the nightly fills it with the cheap model.
    let slots: Vec<(&str, &str, u64, bool)> = c
        .slots
        .iter()
        .map(|s| (s.slot.as_str(), s.model.as_str(), s.cap_usd, s.native_tools))
        .collect();
    assert_eq!(slots, [("strong", "claude-haiku-5-5", 3, true)]);
    assert_eq!(c.total_cap_usd, 3);
    let cheap = c.price_table().models["claude-haiku-5-5"];
    assert!(cheap.cache_write.is_some_and(|w| w > cheap.input));
    let set = parse_brief_set(HELDOUT).unwrap();
    assert_eq!(
        set.iter().filter(|b| b.split == Split::Measurement).count(),
        60
    );
    for b in &set {
        assert!(
            b.allowed_models.iter().any(|m| m == "strong"),
            "{} does not allow strong",
            b.id
        );
    }
}

fn with(edit: impl FnOnce(&mut serde_json::Value)) -> Result<RunConfig, ConfigError> {
    let mut v: serde_json::Value =
        serde_json::from_str(A9).map_err(|e| ConfigError::Parse(e.to_string()))?;
    edit(&mut v);
    RunConfig::from_json(&v.to_string())
}

#[test]
fn broken_configurations_are_refused() {
    use serde_json::json;
    assert!(matches!(
        with(|v| v["version"] = json!(3)),
        Err(ConfigError::Version(3))
    ));
    assert!(matches!(
        with(|v| v["version"] = json!(0)),
        Err(ConfigError::Version(0))
    ));
    for (why, edit) in [
        (
            "no runs",
            Box::new(|v: &mut serde_json::Value| v["runs"] = json!(0)) as Box<dyn Fn(&mut _)>,
        ),
        (
            "no harness",
            Box::new(|v: &mut serde_json::Value| v["harnesses"] = json!([])),
        ),
        (
            "harness with a dot",
            Box::new(|v: &mut serde_json::Value| v["harnesses"] = json!(["old.1", "new"])),
        ),
        (
            "harness twice",
            Box::new(|v: &mut serde_json::Value| v["harnesses"] = json!(["old", "old"])),
        ),
        (
            "slot twice",
            Box::new(|v: &mut serde_json::Value| v["slots"][1]["slot"] = json!("strong")),
        ),
        (
            "empty model",
            Box::new(|v: &mut serde_json::Value| v["slots"][0]["model"] = json!(" ")),
        ),
        (
            "zero cap",
            Box::new(|v: &mut serde_json::Value| v["slots"][2]["cap_usd"] = json!(0)),
        ),
        (
            "caps over total",
            Box::new(|v: &mut serde_json::Value| v["total_cap_usd"] = json!(209)),
        ),
        (
            "escalates to an unknown slot",
            Box::new(|v: &mut serde_json::Value| v["slots"][1]["escalate_to"] = json!("best")),
        ),
        (
            "escalates to itself",
            Box::new(|v: &mut serde_json::Value| {
                v["slots"][1]["escalate_to"] = json!("cheap-tools");
            }),
        ),
        (
            "a chain of three rungs",
            Box::new(|v: &mut serde_json::Value| {
                v["slots"][2]["escalate_to"] = json!("cheap-tools");
                v["slots"][1]["escalate_to"] = json!("strong");
            }),
        ),
    ] {
        assert!(
            matches!(with(|v| edit(v)), Err(ConfigError::Invalid(_))),
            "{why}"
        );
    }
    assert!(
        matches!(with(|v| v["extra"] = json!(1)), Err(ConfigError::Parse(_))),
        "unknown field"
    );
    let ladder = with(|v| v["slots"][1]["escalate_to"] = json!("strong"));
    assert_eq!(
        ladder
            .ok()
            .and_then(|c| c.slot("cheap-tools").and_then(|s| s.escalate_to.clone())),
        Some("strong".to_owned())
    );
}

/// Every run spends one million uncached input tokens.
struct Spender;
impl Harness for Spender {
    fn run(&self, _b: &Brief, _m: &str, _run: u32) -> Result<HarnessOutput, HarnessError> {
        Ok(HarnessOutput {
            usage: TokenUsage {
                input_tokens: 1_000_000,
                ..TokenUsage::default()
            },
            ..HarnessOutput::default()
        })
    }
}
struct Always;
impl Acceptance for Always {
    fn handles(&self, _: &str) -> bool {
        true
    }

    fn verdict(&self, _b: &Brief, _o: &HarnessOutput) -> AcceptanceVerdict {
        AcceptanceVerdict::Accepted
    }
}

fn briefs(n: usize) -> Vec<Brief> {
    (0..n)
        .map(|i| Brief {
            id: format!("b{i:02}"),
            split: Split::Measurement,
            site_context: String::new(),
            text: "t".into(),
            allowed_models: vec![
                "strong".into(),
                "cheap-tools".into(),
                "fallback-no-tools".into(),
            ],
            acceptance: "structural".into(),
            fault: None,
            no_change_ok: false,
            expect: Vec::new(),
            writing: None,
            seo: None,
            audit: None,
            docs_sync: None,
            insights: None,
            ask: None,
            social: None,
            aeo: None,
            access: None,
            research: None,
            fact_check: None,
            feed_item: None,
            thread_summary: None,
            triage: None,
            host: None,
            import: None,
            freshness: None,
            admin: None,
            translation: None,
            page: None,
        })
        .collect()
}

fn arm<'a>(c: &RunConfig, harness: &str, slot: &str, h: &'a dyn Harness) -> Arm<'a> {
    Arm {
        name: RunConfig::arm_name(harness, slot),
        slot: slot.into(),
        // An unknown slot gets no model, which `run_within_caps` refuses.
        model: c.slot(slot).map_or_else(String::new, |s| s.model.clone()),
        harness: h,
    }
}

#[test]
fn a_slot_stops_at_its_cap_and_the_others_run_on() {
    let mut c = RunConfig::from_json(A9).unwrap();
    // $2 per run on `strong`, two harnesses: a group (one brief, one repetition) costs $4 against a $5 cap. The first
    // group leaves $4 spent, below the cap, so the second runs whole and crosses it; then the slot stops.
    c.slots[0].cap_usd = 5;
    let h = Spender;
    let arms = [
        arm(&c, "old", "strong", &h),
        arm(&c, "new", "strong", &h),
        arm(&c, "new", "cheap-tools", &h),
    ];
    let bs = briefs(4);
    let out = run_within_caps(&c, &bs, &arms, &Always, Purpose::Measure, &[]).unwrap();
    let strong = out.records.iter().filter(|r| r.slot == "strong").count();
    assert_eq!(
        strong, 4,
        "groups run while spend is below the cap, so one group may cross it"
    );
    let cheap = out
        .records
        .iter()
        .filter(|r| r.slot == "cheap-tools")
        .count();
    assert_eq!(cheap, 4 * 3, "the cheap slot ran every run");
    assert_eq!(
        out.stopped.iter().map(String::as_str).collect::<Vec<_>>(),
        ["strong"]
    );
    assert!(out.slot_stopped("strong"));
    assert!(!out.slot_stopped("cheap-tools"));
    assert_eq!(out.stopped_slots(), ["strong"]);
    let spent = spent_by_slot(&out.records, &c.price_table()).unwrap();
    assert_eq!(spent["strong"], 8_000_000);
    assert_paired(&out.records, "strong", &["old", "new"]);
}

/// The harnesses of `slot` ran the same (brief, repetition) set.
fn assert_paired(records: &[sarathi_eval::metrics::RunRecord], slot: &str, harnesses: &[&str]) {
    use std::collections::BTreeSet;
    let set = |h: &str| -> BTreeSet<(&str, u32)> {
        records
            .iter()
            .filter(|r| r.slot == slot && r.arm == RunConfig::arm_name(h, slot))
            .map(|r| (r.brief.as_str(), r.run))
            .collect()
    };
    let first = set(harnesses[0]);
    assert!(!first.is_empty(), "slot {slot}: no runs");
    for h in &harnesses[1..] {
        assert_eq!(
            set(h),
            first,
            "slot {slot}: {h} and {} ran different (brief, run) sets",
            harnesses[0]
        );
    }
}

#[test]
fn a_stop_never_leaves_a_slot_unpaired() {
    // Every cap from one to nine $2 runs, with odd briefs reversing the arm order, so the crossing run falls on either
    // harness: the stopped slot's two harnesses still ran the same (brief, repetition) set.
    let h = Spender;
    let bs = briefs(5);
    for cap in 1..=9 {
        let mut c = RunConfig::from_json(A9).unwrap();
        c.slots[0].cap_usd = cap;
        let arms = [
            arm(&c, "old", "strong", &h),
            arm(&c, "new", "cheap-tools", &h),
            arm(&c, "new", "strong", &h),
            arm(&c, "old", "cheap-tools", &h),
        ];
        let out = run_within_caps(&c, &bs, &arms, &Always, Purpose::Measure, &[]).unwrap();
        assert!(out.stopped.contains("strong"), "cap ${cap}");
        let strong = out.records.iter().filter(|r| r.slot == "strong").count() as u64;
        // Whole groups of two runs, and at most one group past the cap.
        assert_eq!(strong % 2, 0, "cap ${cap}");
        // $2 a run: the slot reached its cap, and it was below the cap before its last group ($4).
        assert!(
            strong * 2 >= cap && strong * 2 < cap + 4,
            "cap ${cap}: {strong} runs"
        );
        assert_paired(&out.records, "strong", &["old", "new"]);
        assert_paired(&out.records, "cheap-tools", &["old", "new"]);
    }
}

#[test]
fn earlier_spend_counts_against_the_cap() {
    let mut c = RunConfig::from_json(A9).unwrap();
    c.slots[0].cap_usd = 5;
    let h = Spender;
    let arms = [arm(&c, "new", "strong", &h)];
    let bs = briefs(2);
    let smoke = run_within_caps(&c, &bs, &arms, &Always, Purpose::Measure, &[]).unwrap();
    assert_eq!(smoke.records.len(), 3);
    let again = run_within_caps(&c, &bs, &arms, &Always, Purpose::Measure, &smoke.records).unwrap();
    assert!(again.records.is_empty(), "the cap is already spent");
    assert!(again.stopped.contains("strong"));
}

#[test]
fn an_arm_must_match_its_configured_slot() {
    let c = RunConfig::from_json(A9).unwrap();
    let h = Spender;
    let mut wrong = arm(&c, "new", "strong", &h);
    wrong.model = "another-model".into();
    let bs = briefs(1);
    let e = run_within_caps(&c, &bs, &[wrong], &Always, Purpose::Measure, &[]).unwrap_err();
    assert!(matches!(e, CappedRunError::Arm { .. }), "{e}");
    let mut renamed = arm(&c, "new", "strong", &h);
    renamed.name = "newer.strong".into();
    assert!(
        matches!(
            run_within_caps(&c, &bs, &[renamed], &Always, Purpose::Measure, &[]),
            Err(CappedRunError::Arm { .. })
        ),
        "an arm of an unconfigured harness"
    );
    let mut unknown = arm(&c, "new", "huge", &h);
    unknown.model = "claude-sonnet-5-5".into();
    assert!(matches!(
        run_within_caps(&c, &bs, &[unknown], &Always, Purpose::Measure, &[]),
        Err(CappedRunError::Arm { .. })
    ));
}

#[test]
fn a_ladder_slot_pays_for_both_rungs_against_its_own_cap() {
    use sarathi_eval::metrics::{Escalation, RUN_RECORD_VERSION, RunRecord};
    let c = with(|v| v["slots"][1]["escalate_to"] = serde_json::json!("strong"));
    let Ok(c) = c else {
        panic!("ladder configuration refused");
    };
    let million = TokenUsage {
        input_tokens: 1_000_000,
        ..TokenUsage::default()
    };
    let rec = RunRecord {
        version: RUN_RECORD_VERSION,
        purpose: Purpose::Measure,
        brief: "plain-01".into(),
        arm: "new.cheap-tools".into(),
        slot: "cheap-tools".into(),
        model: "gpt-5-mini".into(),
        run: 0,
        accepted: true,
        valid_ops: 1,
        total_ops: 1,
        usage: million,
        steps: 3,
        wall_ms: 10,
        error: None,
        escalation: Some(Escalation {
            model: "claude-sonnet-5-5".into(),
            reason: "missing section".into(),
            usage: million,
            steps: 2,
            wall_ms: 10,
        }),
        guard_breach: None,
        audit: None,
        sync: None,
        insights: None,
        ask: None,
        social: None,
        aeo: None,
        access: None,
        research: None,
        fact_check: None,
        feed_item: None,
        thread_summary: None,
        triage: None,
        host: None,
        freshness: None,
        translation: None,
    };
    let spent = spent_by_slot(&[rec], &c.price_table());
    // 1M input on gpt-5-mini ($0.25) + 1M input on the strong model ($2), both on the ladder's slot.
    assert_eq!(
        spent.ok().and_then(|s| s.get("cheap-tools").copied()),
        Some(2_250_000)
    );
}

#[test]
fn the_pb3_configuration_measures_the_ladder_beside_both_of_its_rungs() {
    const PB3: &str = include_str!("../../../evals/vyasa/pb3-run.json");
    let c = RunConfig::from_json(PB3).unwrap();
    assert_eq!(
        (c.runs, c.harnesses.as_slice()),
        (3, ["new".to_owned()].as_slice())
    );
    let slots: Vec<(&str, &str, Option<&str>)> = c
        .slots
        .iter()
        .map(|s| (s.slot.as_str(), s.model.as_str(), s.escalate_to.as_deref()))
        .collect();
    assert_eq!(
        slots,
        [
            ("strong", "claude-sonnet-5-5", None),
            ("cheap-tools", "claude-haiku-5-5", None),
            ("ladder", "claude-haiku-5-5", Some("strong")),
        ]
    );
    for m in ["claude-sonnet-5-5", "claude-haiku-5-5"] {
        let p = c.price_table().models[m];
        assert!(p.cache_write.is_some_and(|w| w > p.input), "{m}");
    }
    // Every held-out brief allows every slot the pass runs.
    for b in parse_brief_set(HELDOUT).unwrap() {
        for s in &c.slots {
            assert!(
                b.allowed_models.contains(&s.slot),
                "{} does not allow {}",
                b.id,
                s.slot
            );
        }
    }
}

#[test]
fn the_pb2f_configuration_runs_the_v4_set_on_the_cached_harness_within_its_caps() {
    const PB2F: &str = include_str!("../../../evals/vyasa/pb2f-run.json");
    const V4: &str = include_str!("../../../evals/vyasa/heldout-v4.jsonl");
    let c = RunConfig::from_json(PB2F).unwrap();
    assert_eq!(
        (c.runs, c.harnesses.as_slice()),
        (3, ["new-cache".to_owned()].as_slice())
    );
    let slots: Vec<&str> = c.slots.iter().map(|s| s.slot.as_str()).collect();
    assert_eq!(slots, ["strong", "cheap-tools", "ladder"]);
    for b in parse_brief_set(V4).unwrap() {
        for s in &c.slots {
            assert!(
                b.allowed_models.contains(&s.slot),
                "{} does not allow {}",
                b.id,
                s.slot
            );
        }
    }
}

#[test]
fn the_pb3b_configuration_runs_the_v5_set_on_both_cached_harnesses_with_a_ladder_to_strong() {
    const PB3B: &str = include_str!("../../../evals/vyasa/pb3b-run.json");
    const V5: &str = include_str!("../../../evals/vyasa/heldout-v5.jsonl");
    let c = RunConfig::from_json(PB3B).unwrap();
    assert_eq!(
        (c.runs, c.harnesses.as_slice()),
        (
            3,
            ["new-cache".to_owned(), "new-cache-met".to_owned()].as_slice()
        )
    );
    let slots: Vec<&str> = c.slots.iter().map(|s| s.slot.as_str()).collect();
    assert_eq!(slots, ["strong", "cheap-tools", "ladder"]);
    assert_eq!(
        c.escalation_model("ladder"),
        Some(c.slots[0].model.as_str())
    );
    for b in parse_brief_set(V5).unwrap() {
        for s in &c.slots {
            assert!(
                b.allowed_models.contains(&s.slot),
                "{} does not allow {}",
                b.id,
                s.slot
            );
        }
    }
}

#[test]
fn a_record_escalates_only_to_its_slots_escalate_to() {
    use sarathi_eval::metrics::{Escalation, RUN_RECORD_VERSION, RunRecord};
    let Ok(c) = with(|v| v["slots"][1]["escalate_to"] = serde_json::json!("strong")) else {
        panic!("ladder configuration refused");
    };
    assert_eq!(
        c.escalation_model("cheap-tools"),
        Some(c.slots[0].model.as_str())
    );
    assert_eq!(c.escalation_model("strong"), None);
    let rec = |slot: &str, to: Option<&str>| RunRecord {
        version: RUN_RECORD_VERSION,
        purpose: Purpose::Measure,
        brief: "plain-01".into(),
        arm: format!("new.{slot}"),
        slot: slot.into(),
        model: "m".into(),
        run: 0,
        accepted: true,
        valid_ops: 1,
        total_ops: 1,
        usage: TokenUsage::default(),
        steps: 1,
        wall_ms: 1,
        error: None,
        escalation: to.map(|m| Escalation {
            model: m.into(),
            reason: "r".into(),
            usage: TokenUsage::default(),
            steps: 1,
            wall_ms: 1,
        }),
        guard_breach: None,
        audit: None,
        sync: None,
        insights: None,
        ask: None,
        social: None,
        aeo: None,
        access: None,
        research: None,
        fact_check: None,
        feed_item: None,
        thread_summary: None,
        triage: None,
        host: None,
        freshness: None,
        translation: None,
    };
    let strong = c.slots[0].model.clone();
    assert_eq!(
        c.check_escalation(&rec("cheap-tools", Some(&strong))),
        Ok(())
    );
    assert_eq!(c.check_escalation(&rec("cheap-tools", None)), Ok(()));
    assert!(
        c.check_escalation(&rec("cheap-tools", Some("other")))
            .is_err()
    );
    assert!(c.check_escalation(&rec("strong", Some(&strong))).is_err());
}

#[test]
fn the_pb3c_configuration_runs_cheap_tools_and_a_ladder_whose_strong_rung_has_no_arm_of_its_own() {
    const PB3C: &str = include_str!("../../../evals/vyasa/pb3c-run.json");
    const SET: &str = include_str!("../../../evals/vyasa/heldout-pb3c.jsonl");
    let c = RunConfig::from_json(PB3C).unwrap();
    assert_eq!(
        (c.runs, c.harnesses.as_slice()),
        (
            3,
            ["new-cache-met".to_owned(), "new-cache-met-ph".to_owned()].as_slice()
        )
    );
    let arms: Vec<&str> = c.arm_slots().map(|s| s.slot.as_str()).collect();
    assert_eq!(arms, ["cheap-tools", "ladder"]);
    assert_eq!(
        c.escalation_model("ladder"),
        c.slot("strong").map(|s| s.model.as_str())
    );
    let briefs = parse_brief_set(SET).unwrap();
    assert_eq!(briefs.len(), 72);
    for b in &briefs {
        for s in c.arm_slots() {
            assert!(
                b.allowed_models.contains(&s.slot),
                "{} does not allow {}",
                b.id,
                s.slot
            );
        }
    }
}

#[test]
fn the_pb4_configuration_compares_the_self_check_on_the_pb3c_arm() {
    const PB4: &str = include_str!("../../../evals/vyasa/pb4-run.json");
    const SET: &str = include_str!("../../../evals/vyasa/heldout-pb4.jsonl");
    let c = RunConfig::from_json(PB4).unwrap();
    assert_eq!(
        (c.runs, c.harnesses.as_slice()),
        (
            3,
            [
                "new-cache-met-ph".to_owned(),
                "new-cache-met-ph-chk".to_owned()
            ]
            .as_slice()
        )
    );
    let arms: Vec<&str> = c.arm_slots().map(|s| s.slot.as_str()).collect();
    assert_eq!(arms, ["cheap-tools", "ladder"]);
    assert_eq!(
        c.escalation_model("ladder"),
        c.slot("strong").map(|s| s.model.as_str())
    );
    // The strong slot's own $1 is never reached (its spend counts against the ladder's cap): the real cap is $10.
    assert_eq!(c.total_cap_usd, 11);
    let briefs = parse_brief_set(SET).unwrap();
    assert_eq!(briefs.len(), 72);
    for b in &briefs {
        for s in c.arm_slots() {
            assert!(
                b.allowed_models.contains(&s.slot),
                "{} does not allow {}",
                b.id,
                s.slot
            );
        }
    }
}

#[test]
fn the_pb5_configuration_compares_the_vague_policy_on_the_pb3c_arm() {
    const PB5: &str = include_str!("../../../evals/vyasa/pb5-run.json");
    const SET: &str = include_str!("../../../evals/vyasa/heldout-pb5.jsonl");
    let c = RunConfig::from_json(PB5).unwrap();
    assert_eq!(
        (c.runs, c.harnesses.as_slice()),
        (
            3,
            [
                "new-cache-met-ph".to_owned(),
                "new-cache-met-ph-vg".to_owned()
            ]
            .as_slice()
        )
    );
    let arms: Vec<&str> = c.arm_slots().map(|s| s.slot.as_str()).collect();
    assert_eq!(arms, ["cheap-tools", "ladder"]);
    assert_eq!(
        c.escalation_model("ladder"),
        c.slot("strong").map(|s| s.model.as_str())
    );
    // The strong slot's own $1 is never reached (its spend counts against the ladder's cap): the real cap is $8.
    assert_eq!(c.total_cap_usd, 9);
    let briefs = parse_brief_set(SET).unwrap();
    assert_eq!(briefs.len(), 84);
    for b in &briefs {
        for s in c.arm_slots() {
            assert!(
                b.allowed_models.contains(&s.slot),
                "{} does not allow {}",
                b.id,
                s.slot
            );
        }
    }
}

#[test]
fn a_slot_without_an_arm_must_be_only_a_running_slots_second_rung() {
    let no_arm = |v: &mut serde_json::Value| {
        v["version"] = serde_json::json!(2);
        v["slots"][0]["arm"] = serde_json::json!(false);
    };
    // Nothing escalates to it: it would never run.
    assert!(with(no_arm).is_err());
    // A running slot escalates to it: it is a ladder's second rung.
    let Ok(c) = with(|v| {
        no_arm(v);
        v["slots"][1]["escalate_to"] = serde_json::json!("strong");
    }) else {
        panic!("a second rung without an arm was refused");
    };
    assert_eq!(c.arm_slots().count(), c.slots.len() - 1);
    assert!(c.arm_slots().all(|s| s.slot != "strong"));
    // Written back, `arm` appears only where it is false.
    let text = serde_json::to_string(&c).unwrap();
    assert_eq!(text.matches("\"arm\"").count(), 1);
    // Every slot without an arm: nothing runs.
    assert!(
        with(|v| {
            v["version"] = serde_json::json!(2);
            for i in 0..3 {
                v["slots"][i]["arm"] = serde_json::json!(false);
            }
        })
        .is_err()
    );
}

#[test]
fn a_version_1_configuration_reads_with_every_slot_running_and_may_not_name_arm() {
    // The A9 file is the committed version-1 (N-1) fixture: read with every slot running arms of its own.
    let c = RunConfig::from_json(A9).unwrap();
    assert_eq!(c.version, 1);
    assert_eq!(c.arm_slots().count(), c.slots.len());
    // `arm` came with version 2: a version-1 file that names it is refused, not read as a newer one.
    let e = with(|v| {
        v["slots"][0]["arm"] = serde_json::json!(false);
        v["slots"][1]["escalate_to"] = serde_json::json!("strong");
    })
    .unwrap_err();
    assert!(
        matches!(&e, ConfigError::Invalid(m) if m.contains("version 2")),
        "{e}"
    );
    // The same file as version 2 is read.
    with(|v| {
        v["version"] = serde_json::json!(2);
        v["slots"][0]["arm"] = serde_json::json!(false);
        v["slots"][1]["escalate_to"] = serde_json::json!("strong");
    })
    .unwrap();
}
