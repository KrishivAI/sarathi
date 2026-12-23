// SPDX-License-Identifier: Apache-2.0
//! Azure OpenAI: OpenAI's chat format at a deployment's address, with the key in an `api-key` header.
//!
//! Written from the API description Microsoft publishes (`Azure/azure-rest-api-specs`, `OpenAIInference`). Answers and
//! streams are OpenAI's; the content-filter fields Azure adds are not read.

use std::fmt::Write as _;

use super::openai::{self, Dialect};
use super::{HttpRequest, Target};
use crate::wire::error::TranslateError;
use crate::wire::types::ChatRequest;

/// The chat request for `target`: `{base_url}/openai/deployments/{deployment}/chat/completions?api-version=…`.
pub(super) fn build(target: &Target, req: &ChatRequest) -> Result<HttpRequest, TranslateError> {
    let deployment = path_segment("deployment", target.deployment.as_deref())?;
    let version = target.api_version.as_deref().unwrap_or_default();
    if version.is_empty() {
        return Err(TranslateError::InvalidRequest(
            "an Azure target needs an API version".into(),
        ));
    }
    let dialect = Dialect {
        model: None,
        // Azure's description allows `max_completion_tokens` for reasoning models only, and those refuse
        // `max_tokens`. The deployment does not say which model it runs; a reasoning effort does.
        completion_tokens: req.reasoning_effort.is_some(),
        stream_usage: has_stream_options(version),
    };
    let mut headers = vec![("content-type".to_string(), "application/json".to_string())];
    if let Some(key) = &target.api_key {
        headers.push(("api-key".to_string(), key.clone()));
    }
    Ok(HttpRequest {
        method: "POST",
        url: format!(
            "{}/openai/deployments/{deployment}/chat/completions?api-version={}",
            target.base_url.trim_end_matches('/'),
            percent_encoded(version)
        ),
        headers,
        body: openai::body(req, dialect)?,
    })
}

/// Whether `version` describes `stream_options`: the versions before `2024-09-01-preview` do not, nor does the stable
/// `2024-10-21`. A stream from those reports no token counts.
fn has_stream_options(version: &str) -> bool {
    let dated = version.starts_with(|c: char| c.is_ascii_digit());
    !dated || (version >= "2024-09-01" && version != "2024-10-21")
}

/// `value` escaped as one path segment, so that it cannot reach another path. `.` and `..` are refused: URL parsers
/// resolve them even when they are escaped.
fn path_segment(what: &str, value: Option<&str>) -> Result<String, TranslateError> {
    match value {
        None | Some("") => Err(TranslateError::InvalidRequest(format!(
            "an Azure target needs a {what}"
        ))),
        Some("." | "..") => Err(TranslateError::InvalidRequest(format!(
            "the {what} must not be `.` or `..`"
        ))),
        Some(value) => Ok(percent_encoded(value)),
    }
}

/// `value` with every byte but RFC 3986's unreserved characters escaped.
fn percent_encoded(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            // Writing to a `String` cannot fail.
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::wire::provider::{ProviderKind, StreamDecoder, build_request, parse_response};
    use crate::wire::types::{FinishReason, Message, Role, StreamEvent};

    const KEY: &str = "marker-secret-key";

    fn target(deployment: &str, version: &str) -> Target {
        Target::new(
            ProviderKind::Azure,
            "https://name.openai.azure.com/",
            Some(KEY.into()),
            "gpt-4o",
        )
        .with_deployment(deployment, version)
    }

    fn request() -> ChatRequest {
        let mut req = ChatRequest::new("gpt-4o", vec![Message::text(Role::User, "hi")]);
        req.max_tokens = Some(9);
        req
    }

    fn sent(version: &str, req: &ChatRequest) -> Value {
        let http = build_request(&target("d", version), req).unwrap();
        serde_json::from_slice(&http.body).unwrap()
    }

    #[test]
    fn a_call_goes_to_the_deployment_with_the_key_in_its_header() {
        let http = build_request(&target("my-gpt", "2024-10-21"), &request()).unwrap();
        assert_eq!(http.method, "POST");
        assert_eq!(
            http.url,
            "https://name.openai.azure.com/openai/deployments/my-gpt/chat/completions?api-version=2024-10-21"
        );
        assert_eq!(
            http.headers,
            [
                ("content-type".to_string(), "application/json".to_string()),
                ("api-key".to_string(), KEY.to_string()),
            ]
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&http.body).unwrap(),
            json!({"messages": [{"role": "user", "content": "hi"}], "max_tokens": 9})
        );
    }

    #[test]
    fn the_key_is_only_in_the_header() {
        let target = target("d", "2024-10-21");
        let http = build_request(&target, &request()).unwrap();
        assert!(!http.url.contains(KEY));
        assert!(!String::from_utf8_lossy(&http.body).contains(KEY));
        assert!(!format!("{http:?} {target:?}").contains(KEY));
        let mut keyless = target;
        keyless.api_key = None;
        let http = build_request(&keyless, &request()).unwrap();
        assert!(http.headers.iter().all(|(name, _)| name != "api-key"));
    }

    #[test]
    fn a_name_cannot_leave_its_place_in_the_address() {
        for (deployment, escaped) in [
            ("../../files", "..%2F..%2Ffiles"),
            ("a/b", "a%2Fb"),
            ("a\\b", "a%5Cb"),
            ("a?x=1#y", "a%3Fx%3D1%23y"),
            ("a%2Fb", "a%252Fb"),
            ("é \r\n", "%C3%A9%20%0D%0A"),
        ] {
            let http =
                build_request(&target(deployment, "2024-10-21&key=1#x"), &request()).unwrap();
            let url = reqwest::Url::parse(&http.url).unwrap();
            assert_eq!(
                url.path(),
                format!("/openai/deployments/{escaped}/chat/completions")
            );
            assert_eq!(url.query(), Some("api-version=2024-10-21%26key%3D1%23x"));
            assert_eq!(url.fragment(), None);
        }
    }

    #[test]
    fn a_target_without_a_usable_deployment_or_version_is_refused() {
        let mut bare = target("d", "v");
        bare.deployment = None;
        let mut unversioned = target("d", "v");
        unversioned.api_version = None;
        for (target, message) in [
            (bare, "an Azure target needs a deployment"),
            (target("", "v"), "an Azure target needs a deployment"),
            (target(".", "v"), "the deployment must not be `.` or `..`"),
            (target("..", "v"), "the deployment must not be `.` or `..`"),
            (unversioned, "an Azure target needs an API version"),
            (target("d", ""), "an Azure target needs an API version"),
        ] {
            assert_eq!(
                build_request(&target, &request()).unwrap_err(),
                TranslateError::InvalidRequest(message.into())
            );
        }
    }

    #[test]
    fn a_reasoning_effort_renames_the_output_limit() {
        let mut req = request();
        assert_eq!(sent("2024-12-01-preview", &req)["max_tokens"], 9);
        req.reasoning_effort = Some("low".into());
        let body = sent("2024-12-01-preview", &req);
        assert_eq!(body["max_completion_tokens"], 9);
        assert_eq!(body.get("max_tokens"), None);
        assert_eq!(body["reasoning_effort"], "low");
    }

    #[test]
    fn a_stream_asks_for_counts_where_the_version_describes_it() {
        let mut req = request();
        req.stream = true;
        for (version, asks) in [
            ("2024-06-01", false),
            ("2024-08-01-preview", false),
            ("2024-09-01-preview", true),
            ("2024-10-21", false),
            ("2024-12-01-preview", true),
            ("2025-04-01-preview", true),
            ("preview", true),
        ] {
            let body = sent(version, &req);
            assert_eq!(body["stream"], true, "{version}");
            assert_eq!(body.get("stream_options").is_some(), asks, "{version}");
        }
    }

    #[test]
    fn an_answer_with_filter_results_reads_as_openai() {
        let body = json!({"id": "c", "model": "gpt-4o", "object": "chat.completion",
            "prompt_filter_results": [{"prompt_index": 0, "content_filter_results": {}}],
            "choices": [{"index": 0, "finish_reason": "stop",
                "content_filter_results": {"hate": {"filtered": false, "severity": "safe"}},
                "message": {"role": "assistant", "content": "hello"}}],
            "usage": {"prompt_tokens": 3, "completion_tokens": 1, "total_tokens": 4}});
        let answer = parse_response(ProviderKind::Azure, 200, body.to_string().as_bytes()).unwrap();
        assert_eq!(answer.content, "hello");
        assert_eq!(answer.finish_reason, Some(FinishReason::Stop));
        assert_eq!(answer.usage.unwrap().input_tokens, Some(3));
    }

    #[test]
    fn a_stream_that_opens_with_a_filter_event_reads_at_every_split() {
        let input = concat!(
            "data: {\"choices\":[],\"id\":\"\",\"prompt_filter_results\":[{\"prompt_index\":0}]}\n\n",
            "data: {\"id\":\"c\",\"model\":\"gpt-4o\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hé\"},",
            "\"content_filter_results\":{},\"finish_reason\":null}]}\n\n",
            "data: {\"id\":\"c\",\"model\":\"gpt-4o\",\"choices\":[{\"index\":0,\"delta\":{},",
            "\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n",
        )
        .as_bytes();
        for split in 0..=input.len() {
            let mut decoder = StreamDecoder::new(ProviderKind::Azure);
            let mut events = decoder.feed(&input[..split]).unwrap();
            events.extend(decoder.feed(&input[split..]).unwrap());
            assert!(decoder.take_error().is_none(), "split {split}");
            let text: String = events
                .iter()
                .filter_map(|e| match e {
                    StreamEvent::Delta { text } => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            assert_eq!(text, "hé", "split {split}");
        }
    }
}
