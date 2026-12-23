// SPDX-License-Identifier: Apache-2.0
//! The form of an event the bindings hand out.

use sarathi::protocol::Event;

/// `event` as a JSON object: its fields, with its name first under `"type"`.
///
/// The name is under `"type"` because two events have a field called `kind`. The rest of the text is the event's own
/// JSON, byte for byte, so a number or a tool's input is not rewritten on the way.
///
/// # Errors
/// The event could not be written as JSON.
pub fn event_json(event: &Event) -> Result<String, serde_json::Error> {
    // serde's form is `{"name":{fields}}`, or `"name"` for an event without fields.
    let text = serde_json::to_string(event)?;
    let tagged = text
        .strip_prefix('{')
        .and_then(|t| t.strip_suffix('}'))
        .and_then(|t| t.split_once(':'));
    Ok(match tagged {
        Some((name, body)) => match body.strip_prefix('{') {
            Some("}") => format!("{{\"type\":{name}}}"),
            Some(fields) => format!("{{\"type\":{name},{fields}"),
            None => format!("{{\"type\":{name},\"value\":{body}}}"),
        },
        None => format!("{{\"type\":{text}}}"),
    })
}

#[cfg(test)]
mod tests {
    use sarathi::protocol::{CallId, DeltaKind, RawJson, TurnId};
    use serde_json::{Value, json};

    use super::*;

    fn read(event: &Event) -> Value {
        serde_json::from_str(&event_json(event).unwrap()).unwrap()
    }

    #[test]
    fn the_name_joins_the_fields() {
        let event = Event::Delta {
            block: 1,
            kind: DeltaKind::Text,
            text: "a: {b}".into(),
        };
        assert_eq!(
            read(&event),
            json!({"type": "delta", "block": 1, "kind": "text", "text": "a: {b}"})
        );
        let turn = serde_json::from_value::<TurnId>(json!(3)).unwrap();
        assert_eq!(
            read(&Event::TurnStarted { turn }),
            json!({"type": "turn_started", "turn": 3})
        );
    }

    #[test]
    fn a_tool_input_keeps_its_bytes() {
        let event = Event::PermissionAsked {
            call: serde_json::from_value::<CallId>(json!("toolu_1")).unwrap(),
            tool: "t".into(),
            input: RawJson::from_text("{\"n\": 12345678901234567890123, \"x\": 1.50}").unwrap(),
            subject: Some("notes.md".into()),
        };
        let text = event_json(&event).unwrap();
        assert!(
            text.contains("{\"n\": 12345678901234567890123, \"x\": 1.50}"),
            "{text}"
        );
        assert!(text.contains("\"subject\":\"notes.md\""), "{text}");
    }
}
