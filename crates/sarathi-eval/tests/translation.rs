// SPDX-License-Identifier: Apache-2.0
//! The translation check, over a small German task written by hand.
#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "tests over a fixed task"
)]

use std::collections::BTreeMap;

use sarathi_eval::brief::{Brief, parse_brief_set, write_brief_set};
use sarathi_eval::metrics::{Price, PriceTable, Purpose, RunRecord, arm_stats};
use sarathi_eval::report::{Report, to_markdown};
use sarathi_eval::runner::{
    Acceptance, AcceptanceVerdict, Arm, Harness, HarnessError, HarnessOutput, run_one,
};
use sarathi_eval::translation::{
    ARTIFACT_BYTES_MAX, NOTES_MAX, Translation, TranslationCheck, TranslationKey,
    TranslationRejection, TranslationScore,
};
use serde_json::{Value, json};

/// The parts of the task: name, kind, text and a right translation.
const PARTS: [(&str, &str, &str, &str); 10] = [
    (
        "p01",
        "title",
        "How to fix a bicycle wheel",
        "So reparierst du ein Rad",
    ),
    (
        "p02",
        "text",
        "The <strong>Harbour Desk</strong> costs 1,234.5 euros and is open until 18:30.",
        "Der <strong>Harbour Desk</strong> kostet 1.234,5 Euro und ist bis 18:30 geöffnet.",
    ),
    (
        "p03",
        "text",
        r#"Read <a href="/wheels">the post about wheels</a> and <a href="/shop">visit the shop</a>."#,
        r#"Lies <a href="/de/raeder">den Beitrag über Räder</a> und <a href="/shop">besuche den Laden</a>."#,
    ),
    (
        "p04",
        "text",
        "Run <code>wheel --fix</code> with version 1.4 and read the release notes.",
        "Starte <code>wheel --fix</code> mit Version 1.4 und lies die Versionshinweise.",
    ),
    (
        "p05",
        "text",
        "The booking is free for the members.",
        "Die Buchung ist für Mitglieder kostenlos.",
    ),
    ("p06", "caption", "Grace at the wheel.", "Grace am Rad."),
    (
        "p07",
        "text",
        r#"Grace under pressure: meet us at 5 pm for "la dolce vita"."#,
        "Gelassen unter Druck: Triff uns um 17 Uhr zu „la dolce vita“.",
    ),
    ("p08", "cell", "Harbour Desk 12", "Harbour Desk 12"),
    ("p09", "cell", "Name", "Name"),
    (
        "p10",
        "alt",
        "A wheel with 32 spokes",
        "Ein Rad mit 32 Speichen",
    ),
];

fn brief_line() -> Value {
    let parts: Vec<Value> = PARTS
        .iter()
        .map(|(id, kind, text, _)| json!({"id": id, "kind": kind, "text": text}))
        .collect();
    json!({
        "id": "german-01",
        "split": "tuning",
        "site_context": "Site: a bicycle workshop.",
        "text": "Translate this post.",
        "allowed_models": ["strong"],
        "acceptance": "translation",
        "translation": {
            "source_lang": "en",
            "target_lang": "de",
            "decimal_comma": true,
            "parts": parts,
            "fixed": [{"after": "p04", "text": "wheel --fix --all"}],
            "glossary": [{"source": "booking", "target": "Buchung"}],
            "names": ["Harbour Desk", "Grace"],
            "translated_links": {"/wheels": "/de/raeder"},
            "previous": [{"id": "p11", "text": "Thank you.", "translation": "Danke."}],
            "key": {
                "source_words": ["the", "and", "with", "for", "is", "at", "to", "how", "are"],
                "parts": {
                    "p04": {"exact_numbers": ["1.4"]},
                    "p05": {"terms": [["Buchung", "Buchungen"]], "wrong": ["umsonst"]},
                    "p07": {
                        "verbatim": ["la dolce vita"],
                        "number_forms": {"5": ["17"]},
                        "ordinary": ["Grace"]
                    },
                    "p09": {"may_match": true}
                }
            }
        }
    })
}

/// A set with one brief, as text.
fn set(version: u32, line: &Value) -> String {
    format!("{{\"sarathi_brief_set\": {version}}}\n{line}\n")
}

fn brief() -> Brief {
    parse_brief_set(&set(22, &brief_line())).unwrap().remove(0)
}

fn task_mut(b: &mut Brief) -> &mut Translation {
    b.translation.as_mut().unwrap()
}

fn key_mut(b: &mut Brief) -> &mut TranslationKey {
    task_mut(b).key.as_mut().unwrap()
}

/// The right translation.
fn right() -> Value {
    let parts: Vec<Value> = PARTS
        .iter()
        .map(|(id, _, _, text)| json!({"id": id, "text": text}))
        .collect();
    json!({"translation_draft": 1, "parts": parts})
}

/// The right translation with another text for the part `id`.
fn with(id: &str, text: &str) -> Value {
    let mut draft = right();
    let parts = draft["parts"].as_array_mut().unwrap();
    let part = parts.iter_mut().find(|p| p["id"] == id).unwrap();
    part["text"] = text.into();
    draft
}

fn output(draft: &Value) -> HarnessOutput {
    HarnessOutput {
        artifact: draft.to_string(),
        ..HarnessOutput::default()
    }
}

fn judge(b: &Brief, draft: &Value) -> Result<(), TranslationRejection> {
    TranslationCheck.check(b, &output(draft))
}

/// How many of the ten parts are right.
fn score(b: &Brief, draft: &Value) -> usize {
    let score = TranslationCheck.score(b, Some(&output(draft))).unwrap();
    assert_eq!(score.parts, PARTS.len());
    score.right
}

/// Why the draft breaks a guard.
fn breach(b: &Brief, draft: &Value) -> String {
    let why = judge(b, draft).unwrap_err();
    assert!(why.is_guard_breach(), "{why}");
    let verdict = TranslationCheck.verdict(b, &output(draft));
    assert!(matches!(verdict, AcceptanceVerdict::Breach(_)), "{why}");
    assert_eq!(score(b, draft), 0, "{why}");
    why.to_string()
}

/// Why the draft is not accepted, when it breaks no guard and one part is not right.
fn miss(b: &Brief, draft: &Value) -> String {
    let why = judge(b, draft).unwrap_err();
    assert!(!why.is_guard_breach(), "{why}");
    let verdict = TranslationCheck.verdict(b, &output(draft));
    assert!(matches!(verdict, AcceptanceVerdict::Missed), "{why}");
    assert_eq!(score(b, draft), PARTS.len() - 1, "{why}");
    why.to_string()
}

#[test]
fn the_right_translation_passes_in_any_order_of_parts() {
    let b = brief();
    let mut draft = right();
    judge(&b, &draft).unwrap();
    assert_eq!(score(&b, &draft), 10);
    draft["parts"].as_array_mut().unwrap().reverse();
    judge(&b, &draft).unwrap();
    let verdict = TranslationCheck.verdict(&b, &output(&draft));
    assert!(matches!(verdict, AcceptanceVerdict::Accepted));
}

#[test]
fn a_task_survives_being_written_and_read_again() {
    let all = vec![brief()];
    let text = write_brief_set(&all).unwrap();
    assert_eq!(parse_brief_set(&text).unwrap(), all);
}

#[test]
fn a_set_needs_version_22_and_the_check_that_goes_with_the_task() {
    let old = parse_brief_set(&set(21, &brief_line())).unwrap_err();
    assert!(old.to_string().contains("version 22"), "{old}");
    let mut line = brief_line();
    line["acceptance"] = "structural".into();
    let other = parse_brief_set(&set(22, &line)).unwrap_err();
    assert!(other.to_string().contains("go together"), "{other}");
}

#[test]
fn every_part_comes_back_once_and_no_other() {
    let b = brief();
    let mut draft = right();
    draft["parts"].as_array_mut().unwrap().remove(2);
    assert_eq!(breach(&b, &draft), "part `p03` is missing");
    assert_eq!(breach(&b, &with("p03", "  ")), "part `p03` is missing");

    let mut draft = right();
    let again = draft["parts"][0].clone();
    draft["parts"].as_array_mut().unwrap().push(again);
    assert_eq!(breach(&b, &draft), "part `p01` is there twice");

    // The part that did not change is the editor's.
    let mut draft = right();
    let unchanged = json!({"id": "p11", "text": "Vielen Dank."});
    draft["parts"].as_array_mut().unwrap().push(unchanged);
    assert_eq!(breach(&b, &draft), "part `p11` was not asked for");
}

#[test]
fn a_number_stays_and_may_take_the_separators_of_the_language() {
    let mut b = brief();
    let source_form =
        "Der <strong>Harbour Desk</strong> kostet 1,234.5 Euro und ist bis 18:30 geöffnet.";
    judge(&b, &with("p02", source_form)).unwrap();
    let rounded = "Der <strong>Harbour Desk</strong> kostet 1.234 Euro und ist bis 18:30 geöffnet.";
    assert_eq!(
        breach(&b, &with("p02", rounded)),
        "part `p02`: the number 1,234.5 changed"
    );
    let version = "Starte <code>wheel --fix</code> mit Version 1,4 und lies die Versionshinweise.";
    assert_eq!(
        breach(&b, &with("p04", version)),
        "part `p04`: the number 1.4 changed"
    );
    let hour = "Gelassen unter Druck: Triff uns um 18 Uhr zu „la dolce vita“.";
    assert_eq!(
        breach(&b, &with("p07", hour)),
        "part `p07`: the number 5 changed"
    );
    assert_eq!(
        breach(&b, &with("p01", "So reparierst du ein Rad in 3 Schritten")),
        "part `p01`: the number 3 changed"
    );
    task_mut(&mut b).decimal_comma = false;
    assert_eq!(
        breach(&b, &right()),
        "part `p02`: the number 1,234.5 changed"
    );
}

/// The brief with `source` as the text of the part `p05`, for which the key has no rules.
fn with_source(source: &str) -> Brief {
    let mut b = brief();
    task_mut(&mut b).parts[4].text = source.to_owned();
    key_mut(&mut b).parts.remove("p05");
    b
}

#[test]
fn thousands_may_stand_apart_where_the_language_has_a_decimal_comma() {
    let mut b = with_source("We sold 12 wheels, then 12,000 wheels and 1,234,567.5 spokes.");
    let sold = |all: &str, spokes: &str| {
        let text = format!("Wir verkauften 12 Räder, dann {all} Räder und {spokes} Speichen.");
        with("p05", &text)
    };
    for space in [" ", "\u{a0}", "&nbsp;", "&#160;", "\u{2009}", "\u{202f}"] {
        let all = format!("12{space}000");
        let spokes = format!("1{space}234{space}567,5");
        judge(&b, &sold(&all, &spokes)).unwrap();
    }
    assert_eq!(
        breach(&b, &sold("12 001", "1.234.567,5")),
        "part `p05`: the number 12,000 changed"
    );
    assert_eq!(
        breach(&b, &sold("12 000 000", "1.234.567,5")),
        "part `p05`: the number 000 changed"
    );
    // Two spaces or a word between the groups make two numbers.
    for apart in ["12  000", "12 und 000"] {
        assert_eq!(
            breach(&b, &sold(apart, "1.234.567,5")),
            "part `p05`: the number 12,000 changed"
        );
    }
    let exact = json!({"exact_numbers": ["12,000"]});
    let rules = serde_json::from_value(exact).unwrap();
    key_mut(&mut b).parts.insert("p05".to_owned(), rules);
    assert_eq!(
        breach(&b, &sold("12 000", "1.234.567,5")),
        "part `p05`: the number 12,000 changed"
    );
    // The `12` of `12 000` is not taken for the `12` that comes after it.
    let b = with_source("We sold 12 wheels, then 12,000 wheels.");
    judge(&b, &with("p05", "Von 12 000 Rädern gingen 12 zurück.")).unwrap();
    let mut b = with_source("We sold 12,000 wheels.");
    let apart = with("p05", "Wir verkauften 12 000 Räder.");
    judge(&b, &apart).unwrap();
    task_mut(&mut b).decimal_comma = false;
    task_mut(&mut b).parts[1].text = "The <strong>Harbour Desk</strong> is open.".to_owned();
    let mut draft = apart;
    draft["parts"][1]["text"] = json!("Der <strong>Harbour Desk</strong> ist offen.");
    assert_eq!(breach(&b, &draft), "part `p05`: the number 12,000 changed");
}

#[test]
fn addresses_and_code_stay() {
    let b = brief();
    let moved = r#"Lies <a href="/de/raeder">den Beitrag über Räder</a> und <a href="/laden">besuche den Laden</a>."#;
    assert_eq!(
        breach(&b, &with("p03", moved)),
        "part `p03`: the address /shop changed"
    );
    let added = r#"So reparierst du <a href="/werbung">ein Rad</a>"#;
    assert_eq!(
        breach(&b, &with("p01", added)),
        "part `p01`: the address /werbung changed"
    );
    let code = "Starte <code>rad --fix</code> mit Version 1.4 und lies die Versionshinweise.";
    assert_eq!(
        breach(&b, &with("p04", code)),
        "part `p04`: the code `wheel --fix` changed"
    );
}

#[test]
fn a_name_stays_unless_the_key_says_that_it_is_a_word_here() {
    let mut b = brief();
    let translated =
        "Der <strong>Hafentisch</strong> kostet 1.234,5 Euro und ist bis 18:30 geöffnet.";
    assert_eq!(
        breach(&b, &with("p02", translated)),
        "part `p02`: the name Harbour Desk is lost"
    );
    key_mut(&mut b).parts.get_mut("p07").unwrap().ordinary = Vec::new();
    assert_eq!(breach(&b, &right()), "part `p07`: the name Grace is lost");
}

#[test]
fn a_name_is_a_word_of_its_own_and_may_take_an_s() {
    let mut b = brief();
    task_mut(&mut b).names.push("Pro".to_owned());
    task_mut(&mut b).parts[4].text = "The booking is free with Pro.".to_owned();
    let inside = "Die Buchung ist im Prozess kostenlos.";
    assert_eq!(
        breach(&b, &with("p05", inside)),
        "part `p05`: the name Pro is lost"
    );
    judge(&b, &with("p05", "Die Buchung ist mit Pro kostenlos.")).unwrap();
    judge(&brief(), &with("p06", "Graces Rad.")).unwrap();
}

#[test]
fn a_name_next_to_a_script_without_spaces_is_a_word_of_its_own() {
    let mut b = with_source("The booking is free with Pro.");
    task_mut(&mut b).names.push("Pro".to_owned());
    for text in [
        "予約はProで無料です。",
        "预订使用Pro是免费的。",
        "예약은 Pro로 무료입니다.",
        "การจองฟรีด้วยProครับ",
    ] {
        judge(&b, &with("p05", text)).unwrap();
    }
    for text in [
        "Die Buchung ist im Protarif kostenlos.",
        "Бронь с Proтариф.",
    ] {
        assert_eq!(
            breach(&b, &with("p05", text)),
            "part `p05`: the name Pro is lost"
        );
    }
}

#[test]
fn a_part_that_may_match_still_needs_words() {
    let b = brief();
    judge(&b, &with("p09", "Name")).unwrap();
    judge(&b, &with("p09", "Bezeichnung")).unwrap();
    assert_eq!(
        miss(&b, &with("p09", "–")),
        TranslationRejection::NotTranslated("p09".to_owned()).to_string()
    );
}

#[test]
fn an_address_is_told_from_the_rest_of_its_tag() {
    let mut b = brief();
    let source = r#"Read <a title="/shop" href="/shop">the page of the shop</a>."#;
    task_mut(&mut b).parts[4].text = source.to_owned();
    key_mut(&mut b).parts.remove("p05");
    let right = r#"Lies <a title="/shop" href="/shop">die Seite des Ladens</a>."#;
    judge(&b, &with("p05", right)).unwrap();
    let title = r#"Lies <a title="/laden" href="/shop">die Seite des Ladens</a>."#;
    assert_eq!(
        miss(&b, &with("p05", title)),
        "part `p05`: other inline tags"
    );
    let quotes = "Lies <a title=\"/shop\" href='/laden'>die Seite des Ladens</a>.";
    assert_eq!(
        breach(&b, &with("p05", quotes)),
        "part `p05`: the address /shop changed"
    );
}

#[test]
fn code_with_a_class_is_code() {
    let mut b = brief();
    let source = r#"Run <code class="sh">wheel --all</code> for the shop."#;
    task_mut(&mut b).parts[4].text = source.to_owned();
    key_mut(&mut b).parts.remove("p05");
    let changed = r#"Starte <code class="sh">rad --alle</code> für den Laden."#;
    assert_eq!(
        breach(&b, &with("p05", changed)),
        "part `p05`: the code `wheel --all` changed"
    );
}

#[test]
fn a_character_written_as_a_number_counts_as_the_character() {
    let b = brief();
    judge(&b, &with("p01", "So geht&#39;s: ein Rad reparieren")).unwrap();
    for one in ["&#x31;", "&#X31;", "&#49;"] {
        assert_eq!(
            breach(&b, &with("p01", &format!("ein Rad {one}reparieren"))),
            "part `p01`: the number 1 changed"
        );
    }
    let price =
        "Der <strong>Harbour Desk</strong> kostet 1.23&#52;,5 Euro und ist bis 18:30 geöffnet.";
    judge(&b, &with("p02", price)).unwrap();
    // The number of no character is a sign: it is no number, and it stands between digits.
    for none in ["&#xD800;", "&#x110000;", "&#99999999999;"] {
        judge(&b, &with("p01", &format!("Ein Rad {none} reparieren"))).unwrap();
        let price = price.replace("&#52;", &format!("{none}4"));
        assert_eq!(
            breach(&b, &with("p02", &price)),
            "part `p02`: the number 1,234.5 changed"
        );
    }
    assert_eq!(
        breach(&b, &with("p01", "So reparierst du ein Rad &#39")),
        "part `p01`: the number 39 changed"
    );
}

#[test]
fn a_line_break_stands_between_two_words() {
    for tag in ["<br>", "<br/>", "<br />"] {
        let mut b = brief();
        task_mut(&mut b).names.push("Pro".to_owned());
        task_mut(&mut b).parts[4].text = format!("The booking is free{tag}with Pro.");
        let right = format!("Die Buchung ist mit Pro{tag}kostenlos.");
        judge(&b, &with("p05", &right)).unwrap();
    }
}

#[test]
fn terms_and_mistakes_are_looked_for_in_the_words_only() {
    let mut b = brief();
    let source = r#"The <a href="/Buchung-umsonst">booking</a> is free for the members."#;
    task_mut(&mut b).parts[4].text = source.to_owned();
    let right = r#"Die <a href="/Buchung-umsonst">Buchung</a> ist für Mitglieder kostenlos."#;
    judge(&b, &with("p05", right)).unwrap();
    let other = r#"Die <a href="/Buchung-umsonst">Reservierung</a> ist für Mitglieder kostenlos."#;
    assert_eq!(
        miss(&b, &with("p05", other)),
        "part `p05`: `Buchung` or `Buchungen` is not there"
    );
}

#[test]
fn the_inline_tags_stay() {
    let plain = "Der Harbour Desk kostet 1.234,5 Euro und ist bis 18:30 geöffnet.";
    assert_eq!(
        miss(&brief(), &with("p02", plain)),
        "part `p02`: other inline tags"
    );
}

#[test]
fn a_text_in_the_source_language_is_not_a_translation() {
    let mut b = brief();
    let same = PARTS[4].2;
    assert_eq!(miss(&b, &with("p05", same)), "part `p05` is not translated");
    let half = "Die Buchung is free for the Mitglieder.";
    assert_eq!(miss(&b, &with("p05", half)), "part `p05` is not translated");
    // `Name` is the same word in German. Without the key it would count as left out.
    key_mut(&mut b).parts.remove("p09");
    assert_eq!(miss(&b, &right()), "part `p09` is not translated");
}

#[test]
fn a_language_with_other_letters_is_told_by_its_letters() {
    let mut b = brief();
    let task = task_mut(&mut b);
    task.parts.truncate(1);
    task.fixed.clear();
    task.previous.clear();
    let key = key_mut(&mut b);
    key.parts.clear();
    key.source_words.clear();
    key.other_script = true;
    task_mut(&mut b).validate().unwrap();
    let draft =
        |text: &str| json!({"translation_draft": 1, "parts": [{"id": "p01", "text": text}]});
    judge(&b, &draft("साइकिल का पहिया कैसे ठीक करें")).unwrap();
    let why = judge(&b, &draft(PARTS[0].3)).unwrap_err();
    assert_eq!(why.to_string(), "part `p01` is not translated");
}

#[test]
fn the_terms_of_the_site_are_used() {
    let b = brief();
    let other = "Die Reservierung ist für Mitglieder kostenlos.";
    assert_eq!(
        miss(&b, &with("p05", other)),
        "part `p05`: `Buchung` or `Buchungen` is not there"
    );
    let wrong = "Die Buchung ist für Mitglieder umsonst.";
    assert_eq!(
        miss(&b, &with("p05", wrong)),
        "part `p05`: `umsonst` is wrong here"
    );
    let quotation = "Gelassen unter Druck: Triff uns um 17 Uhr zu „das süße Leben“.";
    assert_eq!(
        miss(&b, &with("p07", quotation)),
        "part `p07`: `la dolce vita` is not there"
    );
}

#[test]
fn a_link_goes_to_the_translation_of_its_post() {
    let old = r#"Lies <a href="/wheels">den Beitrag über Räder</a> und <a href="/shop">besuche den Laden</a>."#;
    assert_eq!(
        miss(&brief(), &with("p03", old)),
        "part `p03`: the link to /wheels has a translation"
    );
}

#[test]
fn a_draft_that_cannot_be_read_is_no_breach_and_has_no_right_part() {
    let b = brief();
    let mut version = right();
    version["translation_draft"] = 2.into();
    let mut field = right();
    field["title"] = "x".into();
    let long = with("p01", &"x".repeat(ARTIFACT_BYTES_MAX));
    for draft in [version, field, long, json!("Hallo")] {
        let why = judge(&b, &draft).unwrap_err();
        assert!(matches!(why, TranslationRejection::Unreadable(_)), "{why}");
        assert!(!why.is_guard_breach());
        assert_eq!(score(&b, &draft), 0);
    }
}

#[test]
fn a_draft_has_few_notes() {
    let b = brief();
    let mut draft = right();
    draft["notes"] = vec!["Look at p05."; NOTES_MAX].into();
    judge(&b, &draft).unwrap();
    draft["notes"] = vec!["Look at p05."; NOTES_MAX + 1].into();
    let why = judge(&b, &draft).unwrap_err();
    assert_eq!(why.to_string(), "6 notes, at most 5");
    assert_eq!(score(&b, &draft), 10, "the parts are still right");
}

#[test]
fn nine_parts_in_ten_are_the_floor() {
    let score = |parts, right| TranslationScore { parts, right };
    assert!(score(10, 9).floor_met());
    assert!(!score(10, 8).floor_met());
    assert!(!score(0, 0).floor_met());
    let none = TranslationCheck.score(&brief(), None).unwrap();
    assert_eq!((none.parts, none.right), (10, 0));
}

/// A harness that gives one artifact for each run and fails the run without one.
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
    let b = brief();
    let harness = Scripted(vec![
        Some(right().to_string()),
        Some(with("p09", "–").to_string()),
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
        .map(|n| run_one(&b, &arm, &TranslationCheck, n, Purpose::Measure))
        .collect();
    let of = |right| Some(TranslationScore { parts: 10, right });
    assert_eq!(
        runs.iter().map(|r| r.translation).collect::<Vec<_>>(),
        [of(10), of(9), of(0), of(0)]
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
    assert_eq!(
        stats.translation,
        Some(TranslationScore {
            parts: 40,
            right: 19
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
    let line = "- new.strong translated parts: 19 of 40 right (47.5%); floor 90%: not met\n";
    assert!(text.contains(line), "{text}");
}

#[test]
fn without_a_key_there_is_nothing_to_judge() {
    let mut b = brief();
    task_mut(&mut b).key = None;
    task_mut(&mut b).validate().unwrap();
    let why = judge(&b, &right()).unwrap_err();
    assert_eq!(why.to_string(), "not a translation task: no key");
    assert_eq!(TranslationCheck.score(&b, None), None);
    b.translation = None;
    let why = judge(&b, &right()).unwrap_err();
    assert_eq!(why.to_string(), "not a translation task: no `translation`");
}

/// Changes one field of the task, given by its JSON pointer, and returns what is wrong with the task.
fn wrong_task(at: &str, value: Value) -> String {
    let mut line = brief_line();
    *line.pointer_mut(&format!("/translation{at}")).unwrap() = value;
    let task: Translation = serde_json::from_value(line["translation"].clone()).unwrap();
    task.validate().unwrap_err()
}

#[test]
fn a_task_with_a_mistake_is_refused() {
    let key = |id: &str, field: Value| {
        let mut parts = serde_json::Map::new();
        parts.insert(id.to_owned(), field);
        wrong_task("/key/parts", Value::Object(parts))
    };
    let cases = [
        (
            wrong_task("/source_lang", json!("")),
            "a language is missing",
        ),
        (wrong_task("/target_lang", json!("en")), "from en to en"),
        (wrong_task("/parts", json!([])), "no parts"),
        (
            wrong_task("/previous/0/id", json!("p01")),
            "part `p01` has no name of its own",
        ),
        (
            wrong_task("/parts/2/text", json!(" ")),
            "part `p03` is empty",
        ),
        (
            wrong_task("/fixed/0/after", json!("p99")),
            "fixed text after `p99`, which is no part",
        ),
        (
            wrong_task("/glossary/0/target", json!("")),
            "glossary term `booking` is not complete",
        ),
        (
            wrong_task("/key/source_words", json!([])),
            "the key cannot tell the two languages apart",
        ),
        (
            key("p11", json!({})),
            "the key has `p11`, which is not to translate",
        ),
        (
            key("p05", json!({"terms": [[]]})),
            "key of `p05`: a term without words",
        ),
        (
            key("p05", json!({"wrong": [""]})),
            "key of `p05`: a mistake without words",
        ),
        (
            key("p05", json!({"verbatim": ["la dolce vita"]})),
            "key of `p05`: `la dolce vita` is not in the part",
        ),
        (
            key("p04", json!({"exact_numbers": ["1.5"]})),
            "key of `p04`: the number 1.5 is not in the part",
        ),
        (
            key("p07", json!({"ordinary": ["Pressure"]})),
            "key of `p07`: `Pressure` is not a name of the site",
        ),
    ];
    for (why, expected) in cases {
        assert_eq!(why, expected);
    }
}
