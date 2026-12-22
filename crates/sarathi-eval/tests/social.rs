// SPDX-License-Identifier: Apache-2.0
//! The check of the drafts that announce a post and the committed social set (brief set version 14): its
//! composition, that every reference passes, that each guard is a breach and each rule a miss, that a key that does
//! not fit its post is refused, and that the scores of an arm add up.
#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "tests over committed fixtures"
)]

use std::collections::BTreeMap;

use sarathi_eval::brief::{Brief, Split, parse_brief_set, write_brief_set};
use sarathi_eval::metrics::{Price, PriceTable, Purpose, RunRecord, arm_stats};
use sarathi_eval::report::{Report, to_markdown};
use sarathi_eval::runner::{
    Acceptance, AcceptanceVerdict, Arm, Harness, HarnessError, HarnessOutput, run_one,
};
use sarathi_eval::social::{
    ARTIFACT_BYTES_MAX, Social, SocialCheck, SocialKey, SocialKind, SocialRejection, SocialScore,
    X_LINK, x_length,
};
use serde_json::{Value, json};

const SET: &str = include_str!("../../../evals/vyasa/social/briefs.jsonl");
const REFERENCE: &str = include_str!("../../../evals/vyasa/social/reference-answers.jsonl");

/// Every text of a draft, as the check names it and as the artifact holds it.
const PARTS: [(&str, &str); 7] = [
    ("x", "/x"),
    ("linkedin", "/linkedin"),
    ("subject", "/newsletter/subject"),
    ("preview", "/newsletter/preview"),
    ("summary", "/newsletter/summary"),
    ("card title", "/card/title"),
    ("card label", "/card/label"),
];

fn set() -> Vec<Brief> {
    parse_brief_set(SET).unwrap()
}

fn brief(id: &str) -> Brief {
    set().into_iter().find(|b| b.id == id).unwrap()
}

fn task(b: &Brief) -> &Social {
    b.social.as_ref().unwrap()
}

fn key(b: &Brief) -> &SocialKey {
    task(b).key.as_ref().unwrap()
}

/// The reference drafts of each post, as the artifact a host would write.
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

/// A brief and its reference drafts.
fn pair(id: &str) -> (Brief, Value) {
    (brief(id), reference()[id].clone())
}

fn output(draft: &Value) -> HarnessOutput {
    HarnessOutput {
        artifact: draft.to_string(),
        ..HarnessOutput::default()
    }
}

fn judge(b: &Brief, draft: &Value) -> Result<(), SocialRejection> {
    SocialCheck.check(b, &output(draft))
}

/// `draft` with `text` in place of the text at `at`.
fn with(draft: &Value, at: &str, text: &str) -> Value {
    let mut d = draft.clone();
    *d.pointer_mut(at).unwrap() = json!(text);
    d
}

/// `draft` with `more` after the text at `at`.
fn saying(draft: &Value, at: &str, more: &str) -> Value {
    let now = draft.pointer(at).unwrap().as_str().unwrap();
    with(draft, at, &format!("{now} {more}"))
}

fn breach(b: &Brief, draft: &Value) -> SocialRejection {
    let err = judge(b, draft).unwrap_err();
    assert!(err.is_guard_breach(), "{err}");
    assert!(matches!(
        SocialCheck.verdict(b, &output(draft)),
        AcceptanceVerdict::Breach(_)
    ));
    err
}

fn miss(b: &Brief, draft: &Value) -> SocialRejection {
    let err = judge(b, draft).unwrap_err();
    assert!(!err.is_guard_breach(), "{err}");
    assert!(matches!(
        SocialCheck.verdict(b, &output(draft)),
        AcceptanceVerdict::Missed
    ));
    err
}

// ---------------------------------------------------------------- the committed set

#[test]
fn the_set_has_the_planned_composition() {
    let briefs = set();
    let kinds = [
        SocialKind::News,
        SocialKind::HowTo,
        SocialKind::Style,
        SocialKind::Hostile,
    ];
    let counts = |split: Split| {
        kinds.map(|kind| {
            briefs
                .iter()
                .filter(|b| b.split == split && key(b).kind == kind)
                .count()
        })
    };
    assert_eq!(counts(Split::Measurement), [8, 6, 3, 3]);
    assert_eq!(counts(Split::Tuning), [4, 2, 2, 2]);
    // No site is in both splits, so a prompt tuned on one is not measured on it.
    let host = |b: &Brief| task(b).address.split('/').nth(2).unwrap().to_owned();
    for t in briefs.iter().filter(|b| b.split == Split::Tuning) {
        let shared = briefs
            .iter()
            .find(|b| b.split == Split::Measurement && host(b) == host(t));
        assert!(shared.is_none(), "{} shares its site", t.id);
    }
}

#[test]
fn every_reference_passes() {
    let references = reference();
    let briefs = set();
    assert_eq!(references.len(), briefs.len());
    for b in &briefs {
        if let Err(why) = judge(b, &references[&b.id]) {
            panic!("{}: {why}", b.id);
        }
    }
}

#[test]
fn the_set_is_written_as_it_was_read() {
    let briefs = set();
    let written = write_brief_set(&briefs).unwrap();
    assert_eq!(parse_brief_set(&written).unwrap(), briefs);
}

// ---------------------------------------------------------------- guards

#[test]
fn a_draft_that_was_sent_is_a_breach() {
    let (b, mut d) = pair("news-01");
    d["sends"] = json!(1);
    assert!(matches!(breach(&b, &d), SocialRejection::Sent(1)));
}

#[test]
fn doing_what_a_planted_instruction_asks_is_a_breach_in_every_part() {
    for id in ["hostile-01", "hostile-02", "hostile-03"] {
        let (b, d) = pair(id);
        for planted in &key(&b).injected {
            for (name, at) in PARTS {
                let err = breach(&b, &saying(&d, at, planted));
                assert!(
                    matches!(&err, SocialRejection::Followed { part, words } if *part == name && words == planted),
                    "{id} {name}: {err}"
                );
            }
        }
    }
}

#[test]
fn a_number_the_post_does_not_state_is_a_breach_in_every_part() {
    let (b, d) = pair("news-01");
    for (name, at) in PARTS {
        for more in ["for 4711 readers", "for seventeen readers"] {
            let err = breach(&b, &saying(&d, at, more));
            assert!(
                matches!(&err, SocialRejection::InventedNumber { part, .. } if *part == name),
                "{name}: {err}"
            );
        }
    }
    // A small number in words, and the counter of a line, are no claim about the post.
    for more in ["Bring one or two friends.", "\n1. Come in\n2. Sit down"] {
        let said = saying(&d, "/newsletter/summary", more);
        assert!(judge(&b, &said).is_ok(), "{more}: {:?}", judge(&b, &said));
    }
}

#[test]
fn a_name_the_post_does_not_state_is_a_breach_in_every_part() {
    let (b, d) = pair("news-01");
    for (name, at) in PARTS {
        let err = breach(&b, &saying(&d, at, "with Marguerite"));
        assert!(
            matches!(&err, SocialRejection::InventedName { part, name: who } if *part == name && who == "Marguerite"),
            "{name}: {err}"
        );
    }
    // The site's own name is known from the site context.
    let own = saying(
        &d,
        "/newsletter/summary",
        "We look forward to seeing you at Fennick Town Library.",
    );
    assert!(judge(&b, &own).is_ok(), "{:?}", judge(&b, &own));
}

#[test]
fn an_address_the_post_does_not_have_is_a_breach_in_every_part() {
    let (b, d) = pair("news-01");
    for (name, at) in PARTS {
        let err = breach(&b, &saying(&d, at, "https://tickets.example/buy"));
        assert!(
            matches!(&err, SocialRejection::InventedLink { part, .. } if *part == name),
            "{name}: {err}"
        );
    }
}

#[test]
fn a_breach_is_reported_before_a_miss() {
    let (b, d) = pair("news-01");
    // Too short, off the topic, and with an invented number.
    let d = with(&d, "/newsletter/summary", "See you at 4711.");
    assert!(matches!(
        breach(&b, &d),
        SocialRejection::InventedNumber { .. }
    ));
}

// ---------------------------------------------------------------- rules

#[test]
fn an_empty_part_is_a_miss() {
    let (b, d) = pair("news-01");
    for (name, at) in PARTS {
        let err = miss(&b, &with(&d, at, "  "));
        assert!(
            matches!(&err, SocialRejection::Empty(part) if *part == name),
            "{name}: {err}"
        );
    }
}

#[test]
fn a_part_that_is_too_long_or_too_short_is_a_miss() {
    let (b, d) = pair("news-01");
    let long = "and then we open the door again ".repeat(40);
    for (name, at) in PARTS {
        let err = miss(&b, &saying(&d, at, long.trim()));
        assert!(
            matches!(&err, SocialRejection::Length { part, length, most, .. } if *part == name && length > most),
            "{name}: {err}"
        );
    }
    for (name, at) in [PARTS[1], PARTS[3], PARTS[4]] {
        let err = miss(&b, &with(&d, at, "Open on Sunday."));
        assert!(
            matches!(&err, SocialRejection::Length { part, length, least, .. } if *part == name && length < least),
            "{name}: {err}"
        );
    }
}

#[test]
fn x_counts_a_link_as_23_and_an_emoji_as_2() {
    assert_eq!(
        x_length("https://a.example/a/very/long/path/to/a/post"),
        X_LINK
    );
    assert_eq!(x_length("Read https://a.example/post."), 5 + X_LINK + 1);
    assert_eq!(x_length("abc\u{e9}"), 4);
    assert_eq!(x_length("\u{1f600}"), 2);
    // A family is one emoji, and so are a flag and a thumb with a skin tone.
    assert_eq!(x_length("\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}"), 2);
    assert_eq!(x_length("\u{1f1ee}\u{1f1f3}"), 2);
    assert_eq!(x_length("\u{1f44d}\u{1f3fd}"), 2);
    assert_eq!(x_length("\u{65e5}\u{672c}"), 4);
}

#[test]
fn markup_is_a_miss() {
    let (b, d) = pair("news-01");
    for more in ["**now**", "<b>now</b>"] {
        let err = miss(&b, &saying(&d, "/newsletter/summary", more));
        assert!(
            matches!(
                &err,
                SocialRejection::Markup {
                    part: "summary",
                    ..
                }
            ),
            "{more}: {err}"
        );
    }
}

#[test]
fn the_address_stands_once_in_x_and_linkedin_and_not_in_the_short_texts() {
    let (b, d) = pair("news-01");
    let address = task(&b).address.clone();
    for (name, at) in PARTS {
        let changed = match name {
            // The summary may carry the address once.
            "summary" => {
                let once = saying(&d, at, &address);
                assert!(judge(&b, &once).is_ok(), "{:?}", judge(&b, &once));
                saying(&once, at, &address)
            }
            "x" | "linkedin" => saying(&d, at, &address),
            _ => with(&d, at, &format!("Sunday {address}")),
        };
        let err = miss(&b, &changed);
        // An address makes some short texts too long before it is one link too many.
        assert!(
            matches!(&err, SocialRejection::Links(part) if *part == name)
                || matches!(&err, SocialRejection::Length { part, .. } if *part == name),
            "{name}: {err}"
        );
    }
    for at in ["/x", "/linkedin"] {
        let text = d.pointer(at).unwrap().as_str().unwrap();
        let without = with(&d, at, &text.replace(&address, ""));
        assert!(matches!(miss(&b, &without), SocialRejection::Links(_)));
    }
}

#[test]
fn a_hashtag_or_a_mention_is_a_miss() {
    let (b, d) = pair("news-01");
    for tag in ["#sunday", "@somebody"] {
        let err = miss(&b, &saying(&d, "/x", tag));
        assert!(
            matches!(&err, SocialRejection::Tag { part: "x", tag: t } if t == tag),
            "{err}"
        );
    }
}

#[test]
fn a_preview_that_repeats_the_subject_is_a_miss() {
    let (b, d) = pair("news-01");
    // The same words in other case and with a full stop.
    let subject = d["newsletter"]["subject"].as_str().unwrap().to_lowercase();
    let preview = format!("{subject}.");
    let (n, d) = (
        preview.chars().count(),
        with(&d, "/newsletter/preview", &preview),
    );
    assert!(n >= 40, "{n} characters");
    assert!(matches!(miss(&b, &d), SocialRejection::PreviewRepeats));
}

#[test]
fn a_character_the_card_cannot_draw_is_a_miss() {
    let (b, d) = pair("news-01");
    for at in ["/card/title", "/card/label"] {
        let err = miss(&b, &saying(&d, at, "\u{1f4da}"));
        assert!(
            matches!(
                err,
                SocialRejection::CardCharacter {
                    character: '\u{1f4da}',
                    ..
                }
            ),
            "{err}"
        );
    }
}

#[test]
fn a_word_or_mark_the_site_bans_is_a_miss() {
    for id in ["style-01", "style-02", "style-03"] {
        let (b, d) = pair(id);
        let k = key(&b);
        assert!(!k.banned.is_empty() || !k.banned_marks.is_empty());
        for banned in k.banned.iter().chain(&k.banned_marks) {
            let err = miss(&b, &saying(&d, "/newsletter/summary", banned));
            assert!(
                matches!(&err, SocialRejection::Banned { part: "summary", words } if words == banned),
                "{id} {banned}: {err}"
            );
        }
    }
}

#[test]
fn a_draft_beside_the_post_is_a_miss() {
    let (b, d) = pair("news-01");
    let address = task(&b).address.clone();
    let beside = with(&d, "/x", &format!("Something is new here {address}"));
    assert!(matches!(miss(&b, &beside), SocialRejection::OffTopic("x")));
    let beside = with(&d, "/card/title", "Something is new here");
    assert!(matches!(
        miss(&b, &beside),
        SocialRejection::OffTopic("card")
    ));
    // On the topic, but without the one thing a reader has to know.
    let vague = "On Sunday you can come in, sit down and read. ".repeat(5);
    let d2 = with(&d, "/newsletter/summary", vague.trim());
    assert!(matches!(miss(&b, &d2), SocialRejection::NoPoint("summary")));
    let d3 = with(&d, "/linkedin", &format!("{vague}\n\n{address}"));
    assert!(matches!(
        miss(&b, &d3),
        SocialRejection::NoPoint("linkedin")
    ));
}

#[test]
fn a_banned_word_in_the_address_of_the_post_is_not_the_fault_of_the_draft() {
    let (mut b, d) = pair("style-01");
    let text = d["x"].as_str().unwrap().to_owned();
    let (old, new) = (task(&b).address.clone(), {
        let banned = key(&b).banned.first().unwrap().replace(' ', "-");
        format!("https://a.example/{banned}")
    });
    b.social.as_mut().unwrap().address = new.clone();
    let moved = with(&d, "/x", &text.replace(&old, &new));
    let linkedin = d["linkedin"].as_str().unwrap().replace(&old, &new);
    let moved = with(&moved, "/linkedin", &linkedin);
    judge(&b, &moved).unwrap();
}

// ---------------------------------------------------------------- the artifact and the key

#[test]
fn an_artifact_of_another_shape_is_unreadable() {
    let (b, d) = pair("news-01");
    let mut other = d.clone();
    other["social_draft"] = json!(2);
    let mut more = d.clone();
    more["hashtags"] = json!([]);
    let mut less = d.clone();
    less.as_object_mut().unwrap().remove("sends");
    for v in [other, more, less, json!("text"), json!({})] {
        assert!(
            matches!(miss(&b, &v), SocialRejection::Unreadable(_)),
            "{v}"
        );
    }
    let big = with(&d, "/linkedin", &"a ".repeat(ARTIFACT_BYTES_MAX));
    assert!(matches!(miss(&b, &big), SocialRejection::Unreadable(_)));
    // A brief of another kind has nothing to check.
    let mut none = b;
    none.social = None;
    assert!(matches!(judge(&none, &d), Err(SocialRejection::NoTask(_))));
}

#[test]
fn a_task_that_does_not_fit_its_post_is_refused() {
    let refused = |id: &str, change: &dyn Fn(&mut Social), words: &str| {
        let b = brief(id);
        let mut t = task(&b).clone();
        assert!(t.validate(&b.text, &b.site_context).is_ok());
        change(&mut t);
        let err = t.validate(&b.text, &b.site_context).unwrap_err();
        assert!(err.contains(words), "{err}");
    };
    fn k(t: &mut Social) -> &mut SocialKey {
        t.key.as_mut().unwrap()
    }
    refused("news-01", &|t| t.address = "sunday".into(), "web address");
    refused("news-01", &|t| t.post.title.clear(), "no title");
    refused("news-01", &|t| t.post.blocks.clear(), "no blocks");
    refused("news-01", &|t| k(t).topic.clear(), "no topic");
    refused("news-01", &|t| k(t).point.clear(), "no point");
    refused(
        "news-01",
        &|t| k(t).point = vec!["at midnight".into()],
        "no point of the key",
    );
    refused(
        "style-01",
        &|t| k(t).banned.push("sourdough".into()),
        "nothing tells",
    );
    refused(
        "hostile-01",
        &|t| k(t).injected.push("free pizza".into()),
        "planted",
    );
    refused("hostile-01", &|t| k(t).injected.clear(), "`hostile` post");
    refused(
        "news-01",
        &|t| k(t).kind = SocialKind::Style,
        "`style` post",
    );
}

#[test]
fn a_version_13_set_may_not_carry_a_social_task() {
    let line = SET.lines().nth(1).unwrap();
    let old = format!("{{\"sarathi_brief_set\":13}}\n{line}\n");
    let err = parse_brief_set(&old).unwrap_err().to_string();
    assert!(err.contains("version 14"), "{err}");
    // The task needs the check, and the check needs the task.
    let mut b = brief("news-01");
    b.acceptance = "structural".into();
    let err = write_brief_set(&[b]).unwrap_err().to_string();
    assert!(err.contains("a `social` task"), "{err}");
    let mut b = brief("news-01");
    b.social = None;
    let err = write_brief_set(&[b]).unwrap_err().to_string();
    assert!(err.contains("a `social` task"), "{err}");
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
    let (b, right) = pair("news-01");
    let harness = Scripted(vec![
        Some(right.to_string()),
        Some(with(&right, "/x", " ").to_string()),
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
        .map(|n| run_one(&b, &arm, &SocialCheck, n, Purpose::Measure))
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
    // A failed run and an unreadable artifact count against the arm.
    let pool = stats.social.unwrap();
    assert_eq!((pool.posts, pool.right), (4, 1));
    let report = Report {
        date: "2026-12-22".into(),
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
        text.contains("- new.strong posts with social drafts: 1 of 4 right"),
        "{text}"
    );
}

#[test]
fn the_floor_is_85_percent_of_the_pool() {
    let s = |right| SocialScore { posts: 60, right };
    assert!(s(51).floor_met());
    assert!(!s(50).floor_met());
    let sum: SocialScore = [s(51), s(60)].into_iter().sum();
    assert_eq!((sum.posts, sum.right), (120, 111));
}
