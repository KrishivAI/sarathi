// Derived from Ultrafast Gateway @ c9c3eaf (MIT); see PROVENANCE.md
// SPDX-License-Identifier: Apache-2.0
//! Embeddings in OpenAI's format: text in, one float vector per text out. No IO.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::wire::error::TranslateError;
use crate::wire::openai_chat::error_envelope;
use crate::wire::provider::{
    HttpRequest, ProviderKind, Target, openai_endpoint, provider_error, saturate,
};

/// What a caller is told when the target cannot embed.
const NOT_SUPPORTED: &str = "This model does not support embeddings.";

/// Texts to embed with one model.
///
/// More fields may be added, so other crates start from [`EmbeddingsRequest::new`] and set fields.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct EmbeddingsRequest {
    /// The model's name.
    pub model: String,
    /// The texts; the answer has one vector for each, in this order.
    pub input: Vec<String>,
    /// The vector length to ask for; `None` leaves it to the model.
    pub dimensions: Option<u32>,
}

impl EmbeddingsRequest {
    /// A request to `model` for one vector per text of `input`, of the model's own length.
    pub fn new<T: Into<String>>(
        model: impl Into<String>,
        input: impl IntoIterator<Item = T>,
    ) -> Self {
        Self {
            model: model.into(),
            input: input.into_iter().map(Into::into).collect(),
            dimensions: None,
        }
    }
}

/// The vectors for one request.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct EmbeddingsResponse {
    /// The model that answered, or the one asked for when the answer names none.
    pub model: String,
    /// One vector per input text, in input order. All have the same length, at least 1, and every number is finite.
    pub vectors: Vec<Vec<f32>>,
    /// The tokens read; `None` when the provider does not report them.
    pub prompt_tokens: Option<u32>,
}

impl ProviderKind {
    /// Whether this crate can ask the provider for embeddings. Anthropic has no embeddings API.
    pub fn supports_embeddings(self) -> bool {
        match self {
            ProviderKind::OpenAi => true,
            ProviderKind::Anthropic => false,
        }
    }
}

/// Builds the HTTP request for `target`, whose model is the one sent.
///
/// # Errors
/// `Unsupported` when the provider has no embeddings API, `InvalidRequest` when there is no input.
pub fn build_request(
    target: &Target,
    request: &EmbeddingsRequest,
) -> Result<HttpRequest, TranslateError> {
    if !target.kind.supports_embeddings() {
        return Err(TranslateError::Unsupported(NOT_SUPPORTED.into()));
    }
    if request.input.is_empty() {
        return Err(TranslateError::InvalidRequest(
            "input must not be empty".into(),
        ));
    }
    let mut body = json!({
        "model": target.model,
        "input": request.input,
        "encoding_format": "float",
    });
    if let Some(n) = request.dimensions {
        body["dimensions"] = n.into();
    }
    let mut http = openai_endpoint(target);
    http.url = format!("{}/embeddings", target.base_url.trim_end_matches('/'));
    http.body = body.to_string().into_bytes();
    Ok(http)
}

#[derive(Deserialize)]
struct Answer {
    model: Option<String>,
    data: Option<Vec<Row>>,
    #[serde(default)]
    usage: Value,
}

#[derive(Deserialize)]
struct Row {
    index: Option<usize>,
    embedding: Vec<f32>,
}

/// Reads the answer to `request`.
///
/// The vectors are put in input order by their `index` (by position when a row has none). An answer that does not
/// hold exactly one finite vector per input, all of one length, is refused, so a vector is never paired with the wrong
/// text and the vectors always fit one column.
///
/// # Errors
/// An error status, an error object in a successful answer, or a body that does not match the request.
pub fn parse_response(
    status: u16,
    body: &[u8],
    request: &EmbeddingsRequest,
) -> Result<EmbeddingsResponse, TranslateError> {
    if status >= 400 {
        return Err(provider_error(status, body));
    }
    if let Some(e) = error_envelope(body) {
        return Err(e);
    }
    let malformed = |m: String| TranslateError::Malformed(m);
    let answer: Answer = serde_json::from_slice(body).map_err(|e| malformed(e.to_string()))?;
    let rows = answer
        .data
        .ok_or_else(|| malformed("response has no data".into()))?;
    let want = request.input.len();
    if rows.len() != want {
        return Err(malformed(format!(
            "{} embeddings for {want} inputs",
            rows.len()
        )));
    }
    let length = rows.first().map_or(0, |r| r.embedding.len());
    let mut slots: Vec<Option<Vec<f32>>> = vec![None; want];
    for (position, row) in rows.into_iter().enumerate() {
        let index = row.index.unwrap_or(position);
        if row.embedding.is_empty() {
            return Err(malformed(format!("embedding {index} is empty")));
        }
        if row.embedding.len() != length {
            return Err(malformed(format!(
                "embedding {index} has {} numbers, another has {length}",
                row.embedding.len()
            )));
        }
        // Reading a number past f32's range gives an infinity.
        if row.embedding.iter().any(|x| !x.is_finite()) {
            return Err(malformed(format!(
                "embedding {index} holds a number that is not finite"
            )));
        }
        match slots.get_mut(index) {
            Some(slot @ None) => *slot = Some(row.embedding),
            Some(Some(_)) => return Err(malformed(format!("two embeddings for input {index}"))),
            None => {
                return Err(malformed(format!(
                    "embedding index {index} is out of range"
                )));
            }
        }
    }
    Ok(EmbeddingsResponse {
        model: answer.model.unwrap_or_else(|| request.model.clone()),
        // As many rows as slots and no slot used twice: every slot is full.
        vectors: slots.into_iter().flatten().collect(),
        prompt_tokens: answer.usage["prompt_tokens"].as_u64().map(saturate),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(kind: ProviderKind) -> Target {
        Target {
            kind,
            base_url: "https://example.test/v1/".into(),
            api_key: Some("k".into()),
            model: "upstream".into(),
        }
    }

    fn request(input: &[&str]) -> EmbeddingsRequest {
        EmbeddingsRequest::new("asked", input.iter().copied())
    }

    fn parse(body: &str) -> Result<EmbeddingsResponse, TranslateError> {
        parse_response(200, body.as_bytes(), &request(&["a", "b"]))
    }

    fn malformed(body: &str) -> String {
        match parse(body) {
            Err(TranslateError::Malformed(m)) => m,
            other => unreachable!("wanted a malformed answer for {body}, got {other:?}"),
        }
    }

    #[test]
    fn openai_request() {
        let mut r = request(&["a", "b"]);
        let http = build_request(&target(ProviderKind::OpenAi), &r).unwrap();
        assert_eq!(http.url, "https://example.test/v1/embeddings");
        assert!(
            http.headers
                .contains(&("authorization".into(), "Bearer k".into()))
        );
        let body: Value = serde_json::from_slice(&http.body).unwrap();
        assert_eq!(
            body,
            json!({"model": "upstream", "input": ["a", "b"], "encoding_format": "float"})
        );
        r.dimensions = Some(8);
        let http = build_request(&target(ProviderKind::OpenAi), &r).unwrap();
        let body: Value = serde_json::from_slice(&http.body).unwrap();
        assert_eq!(body["dimensions"], 8);
    }

    #[test]
    fn a_request_that_cannot_be_sent() {
        assert_eq!(
            build_request(&target(ProviderKind::Anthropic), &request(&["a"])),
            Err(TranslateError::Unsupported(NOT_SUPPORTED.into()))
        );
        assert!(matches!(
            build_request(&target(ProviderKind::OpenAi), &request(&[])),
            Err(TranslateError::InvalidRequest(_))
        ));
    }

    #[test]
    fn vectors_come_back_in_input_order() {
        let r = parse(
            r#"{"model":"m","data":[{"index":1,"embedding":[0.25,2]},{"index":0,"embedding":[0.5,1]}],"usage":{"prompt_tokens":4}}"#,
        )
        .unwrap();
        assert_eq!(
            r,
            EmbeddingsResponse {
                model: "m".into(),
                vectors: vec![vec![0.5, 1.0], vec![0.25, 2.0]],
                prompt_tokens: Some(4),
            }
        );
    }

    #[test]
    fn what_the_answer_leaves_out() {
        let r = parse(r#"{"data":[{"embedding":[1]},{"embedding":[2]}]}"#).unwrap();
        assert_eq!(r.model, "asked");
        assert_eq!(r.vectors, vec![vec![1.0], vec![2.0]]);
        assert_eq!(r.prompt_tokens, None, "not reported is not zero");
    }

    #[test]
    fn an_answer_that_does_not_match_the_request_is_malformed() {
        assert_eq!(malformed("{}"), "response has no data");
        assert_eq!(
            malformed(r#"{"data":[{"index":0,"embedding":[1]}]}"#),
            "1 embeddings for 2 inputs"
        );
        assert_eq!(
            malformed(r#"{"data":[{"embedding":[1]},{"embedding":[2]},{"embedding":[3]}]}"#),
            "3 embeddings for 2 inputs"
        );
        assert_eq!(
            malformed(r#"{"data":[{"embedding":[]},{"embedding":[]}]}"#),
            "embedding 0 is empty"
        );
        assert_eq!(
            malformed(r#"{"data":[{"embedding":[1,2]},{"embedding":[3]}]}"#),
            "embedding 1 has 1 numbers, another has 2"
        );
        assert_eq!(
            malformed(r#"{"data":[{"index":0,"embedding":[1]},{"index":0,"embedding":[2]}]}"#),
            "two embeddings for input 0"
        );
        assert_eq!(
            malformed(r#"{"data":[{"index":0,"embedding":[1]},{"index":2,"embedding":[2]}]}"#),
            "embedding index 2 is out of range"
        );
        assert_eq!(
            malformed(r#"{"data":[{"index":0,"embedding":[1]},{"index":1,"embedding":[1e39]}]}"#),
            "embedding 1 holds a number that is not finite"
        );
        for body in [
            "not json",
            r#"{"data":"x"}"#,
            r#"{"data":[{"index":-1,"embedding":[1]},{"index":1,"embedding":[2]}]}"#,
            r#"{"data":[{"index":0,"embedding":[null]},{"index":1,"embedding":[2]}]}"#,
            r#"{"data":[{"index":0,"embedding":"AACAPw=="},{"index":1,"embedding":[2]}]}"#,
            r#"{"data":[{"index":0},{"index":1,"embedding":[2]}]}"#,
        ] {
            malformed(body);
        }
    }

    #[test]
    fn errors_by_status_and_in_a_successful_answer() {
        let e = parse_response(429, br#"{"error":{"message":"slow"}}"#, &request(&["a"]));
        assert_eq!(
            e,
            Err(TranslateError::Provider {
                status: 429,
                retryable: true,
                message: "slow".into(),
            })
        );
        let e = parse(r#"{"error":{"message":"slow","code":429}}"#);
        assert!(
            matches!(e, Err(TranslateError::Provider { status: 429, .. })),
            "{e:?}"
        );
    }
}
