// Derived from Ultrafast Gateway @ c9c3eaf (MIT); see PROVENANCE.md
// SPDX-License-Identifier: Apache-2.0
//! Gemini's batch embeddings call.

use serde::Deserialize;
use serde_json::{Value, json};

use super::{EmbeddingsRequest, EmbeddingsResponse, Row, check_error, in_input_order, malformed};
use crate::wire::error::TranslateError;
use crate::wire::provider::{HttpRequest, Target, gemini_post, saturate};

/// The most texts Gemini takes in one request.
pub const GEMINI_MAX_INPUTS: usize = 100;

pub(super) fn build(
    target: &Target,
    request: &EmbeddingsRequest,
) -> Result<HttpRequest, TranslateError> {
    if request.input.len() > GEMINI_MAX_INPUTS {
        return Err(TranslateError::InvalidRequest(format!(
            "Gemini takes at most {GEMINI_MAX_INPUTS} texts in one request"
        )));
    }
    let (mut http, model) = gemini_post(target, "batchEmbedContents")?;
    let name = format!("models/{model}");
    let requests: Vec<Value> = request
        .input
        .iter()
        .map(|text| {
            let mut one = json!({
                "model": name,
                "content": { "parts": [{ "text": text }] },
            });
            if let Some(n) = request.dimensions {
                one["outputDimensionality"] = n.into();
            }
            one
        })
        .collect();
    http.body = json!({ "requests": requests }).to_string().into_bytes();
    Ok(http)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Answer {
    embeddings: Vec<Embedding>,
    #[serde(default)]
    usage_metadata: Value,
}

#[derive(Deserialize)]
struct Embedding {
    values: Vec<f32>,
}

/// Gemini's vectors have no index: they are in the order of the inputs.
pub(super) fn parse(
    status: u16,
    body: &[u8],
    request: &EmbeddingsRequest,
) -> Result<EmbeddingsResponse, TranslateError> {
    check_error(status, body)?;
    let answer: Answer = serde_json::from_slice(body).map_err(|e| malformed(e.to_string()))?;
    let rows = answer
        .embeddings
        .into_iter()
        .map(|e| Row {
            index: None,
            embedding: e.values,
        })
        .collect();
    Ok(EmbeddingsResponse {
        model: request.model.clone(),
        vectors: in_input_order(rows, request.input.len())?,
        prompt_tokens: answer.usage_metadata["promptTokenCount"]
            .as_u64()
            .map(saturate),
    })
}

#[cfg(test)]
mod tests {
    use super::super::{build_request, parse_response_from};
    use super::*;
    use crate::wire::provider::ProviderKind;

    const KEY: &str = "marker-secret-key";

    fn target(kind: ProviderKind) -> Target {
        let target = Target::new(kind, "https://provider.test/", Some(KEY.into()), "embed-1");
        if kind == ProviderKind::Azure {
            target.with_deployment("my embed", "2024-10-21")
        } else {
            target
        }
    }

    fn two() -> EmbeddingsRequest {
        EmbeddingsRequest::new("embed-1", ["a", "b"])
    }

    fn body_of(r: &HttpRequest) -> Value {
        serde_json::from_slice(&r.body).unwrap()
    }

    fn header<'a>(r: &'a HttpRequest, name: &str) -> Option<&'a str> {
        let found = r.headers.iter().find(|(n, _)| n == name);
        found.map(|(_, v)| v.as_str())
    }

    fn parse(body: &str) -> Result<EmbeddingsResponse, TranslateError> {
        parse_response_from(ProviderKind::Gemini, 200, body.as_bytes(), &two())
    }

    #[test]
    fn limits_the_number_of_texts() {
        let mut req = EmbeddingsRequest::new("m", vec!["a"; GEMINI_MAX_INPUTS]);
        assert!(build_request(&target(ProviderKind::Gemini), &req).is_ok());
        req.input.push("a".into());
        assert!(build_request(&target(ProviderKind::Gemini), &req).is_err());
        assert!(build_request(&target(ProviderKind::OpenAi), &req).is_ok());
    }

    #[test]
    fn asks_an_azure_deployment() {
        let r = build_request(&target(ProviderKind::Azure), &two()).unwrap();
        assert_eq!(
            r.url,
            "https://provider.test/openai/deployments/my%20embed/embeddings?api-version=2024-10-21"
        );
        assert_eq!(header(&r, "api-key"), Some(KEY));
        assert_eq!(header(&r, "authorization"), None);
        assert_eq!(
            body_of(&r),
            json!({ "input": ["a", "b"], "encoding_format": "float" })
        );
        let mut incomplete = target(ProviderKind::Azure);
        incomplete.deployment = None;
        assert!(build_request(&incomplete, &two()).is_err());
    }

    #[test]
    fn asks_gemini_in_one_batch() {
        let mut t = target(ProviderKind::Gemini);
        t.model = "models/embed-1".into();
        let mut req = two();
        req.dimensions = Some(8);
        let r = build_request(&t, &req).unwrap();
        assert_eq!(
            r.url,
            "https://provider.test/v1beta/models/embed-1:batchEmbedContents"
        );
        assert_eq!(header(&r, "x-goog-api-key"), Some(KEY));
        let one = |text: &str| {
            json!({
                "model": "models/embed-1",
                "content": { "parts": [{ "text": text }] },
                "outputDimensionality": 8,
            })
        };
        assert_eq!(body_of(&r), json!({ "requests": [one("a"), one("b")] }));
    }

    #[test]
    fn the_key_is_in_no_debug_text() {
        for kind in [
            ProviderKind::OpenAi,
            ProviderKind::Azure,
            ProviderKind::Gemini,
        ] {
            let r = build_request(&target(kind), &two()).unwrap();
            assert!(!r.url.contains(KEY), "{kind:?}");
            assert!(!format!("{r:?}").contains(KEY), "{kind:?}");
        }
    }

    #[test]
    fn reads_geminis_answer() {
        let answer = parse(
            r#"{"embeddings":[{"values":[0.5,1]},{"values":[2,3]}],"usageMetadata":{"promptTokenCount":4}}"#,
        )
        .unwrap();
        assert_eq!(answer.vectors, [[0.5, 1.0], [2.0, 3.0]]);
        assert_eq!(answer.model, "embed-1");
        assert_eq!(answer.prompt_tokens, Some(4));
        let answer = parse(r#"{"embeddings":[{"values":[0.5]},{"values":[2]}]}"#).unwrap();
        assert_eq!(answer.prompt_tokens, None);
    }

    #[test]
    fn a_wrong_answer_is_malformed() {
        for body in [
            "{}",
            r#"{"embeddings":[{"values":[0.5]}]}"#,
            r#"{"embeddings":[{"values":[0.5]},{"values":[]}]}"#,
            r#"{"embeddings":[{"values":[0.5]},{"values":[1,2]}]}"#,
            r#"{"embeddings":[{"values":[0.5]},{"values":[1e39]}]}"#,
        ] {
            let e = parse(body).unwrap_err();
            assert!(matches!(e, TranslateError::Malformed(_)), "{body}: {e:?}");
        }
    }

    #[test]
    fn an_error_is_the_providers_error() {
        let body = r#"{"error":{"message":"slow down","code":429}}"#;
        for status in [429, 200] {
            let e = parse_response_from(ProviderKind::Gemini, status, body.as_bytes(), &two());
            assert!(
                matches!(&e, Err(TranslateError::Provider { status: 429, message, .. }) if message == "slow down"),
                "{status}: {e:?}"
            );
        }
    }
}
