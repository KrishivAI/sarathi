// Derived from Ultrafast Gateway @ c9c3eaf (MIT); see PROVENANCE.md
// SPDX-License-Identifier: Apache-2.0
//! Embeddings: OpenAI's request and answer for the clients of a server, and
//! what OpenAI, Azure and Gemini take and give. Text input only.
//!
//! An answer has one vector for each input, in the order of the inputs, or
//! it is an error: vectors that are swapped or missing look like any other.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::error::TranslateError;
use super::ingress::{MAX_REQUEST_BYTES, invalid, json_error, note_ignored, reject_unknown};
use super::provider::{
    HttpRequest, ProviderKind, Target, gemini_post, openai_post, provider_error, saturate,
};

/// The most texts in one request; OpenAI's limit.
pub const MAX_INPUTS: usize = 2048;

/// The most texts Gemini takes in one request.
pub const GEMINI_MAX_INPUTS: usize = 100;

/// How the vectors are written in the answer to a client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum Encoding {
    /// An array of numbers.
    #[default]
    Float,
    /// The numbers as little-endian `f32`, in base64.
    Base64,
}

/// Texts to embed.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct EmbeddingsRequest {
    /// The model.
    pub model: String,
    /// The texts, at least one.
    pub input: Vec<String>,
    /// The length of the vectors, for models that can shorten them.
    pub dimensions: Option<u32>,
    /// How the client wants the vectors written. Providers are always asked for numbers.
    pub encoding: Encoding,
    /// The fields of a client's request that have no place here.
    pub dropped: Vec<String>,
}

impl EmbeddingsRequest {
    /// A request for the vectors of `input`, at the model's own length.
    #[must_use]
    pub fn new(model: impl Into<String>, input: Vec<String>) -> Self {
        Self {
            model: model.into(),
            input,
            dimensions: None,
            encoding: Encoding::Float,
            dropped: Vec::new(),
        }
    }
}

/// The vectors, in the order of the inputs.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct EmbeddingsResponse {
    /// The model that answered; the one asked for when the provider names none.
    pub model: String,
    /// One vector for each input. Every number is finite.
    pub vectors: Vec<Vec<f32>>,
    /// The tokens of the inputs; `None` when the provider did not report them.
    pub prompt_tokens: Option<u32>,
}

impl ProviderKind {
    /// Whether [`build_request`] can ask this provider for embeddings.
    #[must_use]
    pub fn supports_embeddings(self) -> bool {
        matches!(
            self,
            ProviderKind::OpenAi | ProviderKind::Azure | ProviderKind::Gemini
        )
    }
}

#[derive(Deserialize)]
struct WireRequest {
    model: String,
    input: Value,
    #[serde(default)]
    dimensions: Option<u32>,
    #[serde(default)]
    encoding_format: Option<String>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

/// Reads the body of a client's request.
///
/// # Errors
/// `InvalidRequest` for a body that is too large, is not JSON or does not
/// have the shape of the format; `Unsupported` for input that is not text and
/// for fields that are not known here.
pub fn parse_request(body: &[u8]) -> Result<EmbeddingsRequest, TranslateError> {
    if body.len() > MAX_REQUEST_BYTES {
        return Err(invalid(&format!(
            "the request body is larger than {MAX_REQUEST_BYTES} bytes"
        )));
    }
    let wire: WireRequest = serde_json::from_slice(body).map_err(|e| json_error(&e))?;
    reject_unknown(&wire.extra, &["user"])?;
    let mut dropped = Vec::new();
    note_ignored(&wire.extra, &["user"], "", &mut dropped);
    let encoding = match wire.encoding_format.as_deref() {
        None | Some("float") => Encoding::Float,
        Some("base64") => Encoding::Base64,
        Some(_) => return Err(invalid("encoding_format must be 'float' or 'base64'")),
    };
    if wire.dimensions == Some(0) {
        return Err(invalid("dimensions must be at least 1"));
    }
    let input = match wire.input {
        Value::String(text) => vec![text],
        Value::Array(items) => {
            if items.len() > MAX_INPUTS {
                return Err(invalid(&format!(
                    "input must have at most {MAX_INPUTS} texts"
                )));
            }
            items
                .into_iter()
                .map(|item| match item {
                    Value::String(text) => Ok(text),
                    _ => Err(text_only()),
                })
                .collect::<Result<_, _>>()?
        }
        _ => return Err(text_only()),
    };
    if input.is_empty() {
        return Err(no_input());
    }
    Ok(EmbeddingsRequest {
        model: wire.model,
        input,
        dimensions: wire.dimensions,
        encoding,
        dropped,
    })
}

fn text_only() -> TranslateError {
    TranslateError::Unsupported("input must be a text or a list of texts".into())
}

fn no_input() -> TranslateError {
    invalid("input must not be empty")
}

fn not_supported(kind: ProviderKind) -> TranslateError {
    TranslateError::Unsupported(format!("{} targets have no embeddings", kind.as_str()))
}

#[derive(Serialize)]
struct Answer<'a> {
    object: &'static str,
    data: Vec<Embedding<'a>>,
    model: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    usage: Option<AnswerUsage>,
}

#[derive(Serialize)]
struct Embedding<'a> {
    object: &'static str,
    index: usize,
    embedding: Vector<'a>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Vector<'a> {
    Float(&'a [f32]),
    Base64(String),
}

#[derive(Serialize)]
struct AnswerUsage {
    prompt_tokens: u32,
    total_tokens: u32,
}

/// Writes the answer to a client. `usage` is left out when the provider did
/// not report it.
///
/// # Errors
/// `Malformed` when the answer cannot be written as JSON.
pub fn write_response(
    response: &EmbeddingsResponse,
    encoding: Encoding,
) -> Result<Vec<u8>, TranslateError> {
    let data = response
        .vectors
        .iter()
        .enumerate()
        .map(|(index, vector)| Embedding {
            object: "embedding",
            index,
            embedding: match encoding {
                Encoding::Float => Vector::Float(vector),
                Encoding::Base64 => {
                    let bytes: Vec<u8> = vector.iter().flat_map(|n| n.to_le_bytes()).collect();
                    Vector::Base64(base64(&bytes))
                }
            },
        })
        .collect();
    let answer = Answer {
        object: "list",
        data,
        model: &response.model,
        usage: response.prompt_tokens.map(|n| AnswerUsage {
            prompt_tokens: n,
            total_tokens: n,
        }),
    };
    serde_json::to_vec(&answer).map_err(|e| TranslateError::Malformed(e.to_string()))
}

/// RFC 4648's base64 with padding.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let at = |i: usize| u32::from(group.get(i).copied().unwrap_or(0));
        let bits = (at(0) << 16) | (at(1) << 8) | at(2);
        for i in 0..4 {
            if i <= group.len() {
                let digit = (bits >> (18 - 6 * i)) & 63;
                out.push(char::from(ALPHABET[digit as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The request for `target`.
///
/// # Errors
/// `Unsupported` for a provider without embeddings, `InvalidRequest` for no
/// input, more than the provider takes, or a target that lacks a part of its
/// address.
pub fn build_request(
    target: &Target,
    req: &EmbeddingsRequest,
) -> Result<HttpRequest, TranslateError> {
    if req.input.is_empty() {
        return Err(no_input());
    }
    let (mut http, body) = if let Some(http) = openai_post(target, "embeddings") {
        let mut body = json!({ "input": req.input, "encoding_format": "float" });
        // Azure's address names the deployment instead.
        if target.kind == ProviderKind::OpenAi {
            body["model"] = json!(target.model);
        }
        if let Some(n) = req.dimensions {
            body["dimensions"] = json!(n);
        }
        (http?, body)
    } else if target.kind == ProviderKind::Gemini {
        if req.input.len() > GEMINI_MAX_INPUTS {
            return Err(invalid(&format!(
                "Gemini takes at most {GEMINI_MAX_INPUTS} texts in one request"
            )));
        }
        let (http, model) = gemini_post(target, "batchEmbedContents")?;
        let name = format!("models/{model}");
        let requests: Vec<Value> = req
            .input
            .iter()
            .map(|text| {
                let mut one = json!({
                    "model": name,
                    "content": { "parts": [{ "text": text }] },
                });
                if let Some(n) = req.dimensions {
                    one["outputDimensionality"] = json!(n);
                }
                one
            })
            .collect();
        (http, json!({ "requests": requests }))
    } else {
        return Err(not_supported(target.kind));
    };
    http.body = serde_json::to_vec(&body).map_err(|e| invalid(&e.to_string()))?;
    Ok(http)
}

#[derive(Deserialize)]
struct OpenAiAnswer {
    data: Vec<OpenAiEmbedding>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    usage: Option<OpenAiUsage>,
}

#[derive(Deserialize)]
struct OpenAiEmbedding {
    #[serde(default)]
    index: Option<usize>,
    embedding: Vec<f32>,
}

#[derive(Deserialize)]
struct OpenAiUsage {
    #[serde(default)]
    prompt_tokens: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GeminiAnswer {
    embeddings: Vec<GeminiEmbedding>,
    #[serde(default)]
    usage_metadata: Option<GeminiUsage>,
}

#[derive(Deserialize)]
struct GeminiEmbedding {
    values: Vec<f32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GeminiUsage {
    #[serde(default)]
    prompt_token_count: Option<u64>,
}

/// Reads `target`'s answer to `req`.
///
/// # Errors
/// `Provider` for an error status; `Malformed` for an answer of another
/// shape, or whose vectors do not match the inputs one to one;
/// `Unsupported` for a provider without embeddings.
pub fn parse_response(
    target: &Target,
    req: &EmbeddingsRequest,
    status: u16,
    body: &[u8],
) -> Result<EmbeddingsResponse, TranslateError> {
    if !target.kind.supports_embeddings() {
        return Err(not_supported(target.kind));
    }
    if status >= 400 {
        return Err(provider_error(status, body));
    }
    let bad = |e: serde_json::Error| malformed(&e.to_string());
    let count = req.input.len();
    let (model, vectors, tokens) = if target.kind == ProviderKind::Gemini {
        let answer: GeminiAnswer = serde_json::from_slice(body).map_err(bad)?;
        let vectors: Vec<Vec<f32>> = answer.embeddings.into_iter().map(|e| e.values).collect();
        let tokens = answer.usage_metadata.and_then(|u| u.prompt_token_count);
        (None, vectors, tokens)
    } else {
        let answer: OpenAiAnswer = serde_json::from_slice(body).map_err(bad)?;
        let vectors = in_order(answer.data)?;
        let tokens = answer.usage.and_then(|u| u.prompt_tokens);
        (answer.model, vectors, tokens)
    };
    if vectors.len() != count {
        return Err(malformed(&format!(
            "{} embeddings for {count} inputs",
            vectors.len()
        )));
    }
    if vectors
        .iter()
        .any(|v| v.is_empty() || v.iter().any(|n| !n.is_finite()))
    {
        return Err(malformed(
            "an embedding is empty or holds a number out of range",
        ));
    }
    Ok(EmbeddingsResponse {
        model: model
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| target.model.clone()),
        vectors,
        prompt_tokens: tokens.map(saturate),
    })
}

/// The vectors by their `index`; one without an index has its place in the
/// list. Two for one input, or none, is an error.
fn in_order(data: Vec<OpenAiEmbedding>) -> Result<Vec<Vec<f32>>, TranslateError> {
    let mut items: Vec<(usize, Vec<f32>)> = data
        .into_iter()
        .enumerate()
        .map(|(place, item)| (item.index.unwrap_or(place), item.embedding))
        .collect();
    items.sort_by_key(|(index, _)| *index);
    if items
        .iter()
        .enumerate()
        .any(|(place, (index, _))| place != *index)
    {
        return Err(malformed("the embeddings are not numbered from 0"));
    }
    Ok(items.into_iter().map(|(_, vector)| vector).collect())
}

fn malformed(message: &str) -> TranslateError {
    TranslateError::Malformed(message.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        EmbeddingsRequest::new("embed-1", vec!["a".into(), "b".into()])
    }

    fn body_of(r: &HttpRequest) -> Value {
        serde_json::from_slice(&r.body).unwrap()
    }

    fn header<'a>(r: &'a HttpRequest, name: &str) -> Option<&'a str> {
        let found = r.headers.iter().find(|(n, _)| n == name);
        found.map(|(_, v)| v.as_str())
    }

    fn openai(body: &Value) -> Result<EmbeddingsResponse, TranslateError> {
        let body = body.to_string();
        parse_response(&target(ProviderKind::OpenAi), &two(), 200, body.as_bytes())
    }

    #[test]
    fn reads_one_text_and_a_list() {
        let one = parse_request(br#"{"model":"m","input":"hi"}"#).unwrap();
        assert_eq!(one, EmbeddingsRequest::new("m", vec!["hi".into()]));
        let many = parse_request(
            br#"{"model":"m","input":["a","b"],"dimensions":256,"encoding_format":"base64","user":"u"}"#,
        )
        .unwrap();
        assert_eq!(many.input, ["a", "b"]);
        assert_eq!(many.dimensions, Some(256));
        assert_eq!(many.encoding, Encoding::Base64);
        assert_eq!(many.dropped, ["user"]);
    }

    #[test]
    fn refuses_what_it_cannot_keep() {
        for body in [
            r#"{"model":"m","input":[1,2]}"#,
            r#"{"model":"m","input":[[1,2]]}"#,
            r#"{"model":"m","input":7}"#,
            r#"{"model":"m","input":"a","task":"search"}"#,
        ] {
            let e = parse_request(body.as_bytes()).unwrap_err();
            assert!(matches!(e, TranslateError::Unsupported(_)), "{body}: {e:?}");
        }
        for body in [
            "{",
            r#"{"input":"a"}"#,
            r#"{"model":"m"}"#,
            r#"{"model":"m","input":[]}"#,
            r#"{"model":"m","input":"a","dimensions":0}"#,
            r#"{"model":"m","input":"a","encoding_format":"int8"}"#,
        ] {
            let e = parse_request(body.as_bytes()).unwrap_err();
            assert!(
                matches!(e, TranslateError::InvalidRequest(_)),
                "{body}: {e:?}"
            );
        }
    }

    #[test]
    fn limits_the_number_of_texts() {
        let body = |n: usize| json!({ "model": "m", "input": vec!["a"; n] }).to_string();
        assert!(parse_request(body(MAX_INPUTS).as_bytes()).is_ok());
        assert!(parse_request(body(MAX_INPUTS + 1).as_bytes()).is_err());

        let mut req = EmbeddingsRequest::new("m", vec!["a".into(); GEMINI_MAX_INPUTS]);
        assert!(build_request(&target(ProviderKind::Gemini), &req).is_ok());
        req.input.push("a".into());
        assert!(build_request(&target(ProviderKind::Gemini), &req).is_err());
        assert!(build_request(&target(ProviderKind::OpenAi), &req).is_ok());
    }

    #[test]
    fn asks_openai_for_numbers() {
        let mut req = two();
        req.dimensions = Some(8);
        req.encoding = Encoding::Base64;
        let r = build_request(&target(ProviderKind::OpenAi), &req).unwrap();
        assert_eq!(r.url, "https://provider.test/embeddings");
        assert_eq!(
            header(&r, "authorization"),
            Some("Bearer marker-secret-key")
        );
        assert_eq!(
            body_of(&r),
            json!({ "model": "embed-1", "input": ["a", "b"], "encoding_format": "float", "dimensions": 8 })
        );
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
    fn some_providers_have_no_embeddings() {
        for kind in [ProviderKind::Anthropic, ProviderKind::Responses] {
            assert!(!kind.supports_embeddings());
            for e in [
                build_request(&target(kind), &two()).unwrap_err(),
                parse_response(&target(kind), &two(), 200, b"{}").unwrap_err(),
            ] {
                assert!(matches!(e, TranslateError::Unsupported(_)), "{e:?}");
            }
        }
        let none = EmbeddingsRequest::new("m", Vec::new());
        assert!(build_request(&target(ProviderKind::OpenAi), &none).is_err());
    }

    #[test]
    fn puts_the_vectors_in_the_order_of_the_inputs() {
        let answer = openai(&json!({
            "model": "embed-1-2026",
            "data": [
                { "index": 1, "embedding": [3.0, 4.0] },
                { "index": 0, "embedding": [1.0, 2.0] },
            ],
            "usage": { "prompt_tokens": 5, "total_tokens": 5 },
        }))
        .unwrap();
        assert_eq!(answer.model, "embed-1-2026");
        assert_eq!(answer.vectors, [[1.0, 2.0], [3.0, 4.0]]);
        assert_eq!(answer.prompt_tokens, Some(5));

        let plain = openai(&json!({ "data": [{ "embedding": [1] }, { "embedding": [2] }] }));
        let plain = plain.unwrap();
        assert_eq!(plain.vectors, [[1.0], [2.0]]);
        assert_eq!(plain.model, "embed-1");
        assert_eq!(plain.prompt_tokens, None);
    }

    #[test]
    fn refuses_vectors_that_do_not_match_the_inputs() {
        let of = |indices: &[usize]| {
            let item = |i: &usize| json!({ "index": i, "embedding": [1.0] });
            json!({ "data": indices.iter().map(item).collect::<Vec<_>>() })
        };
        assert!(openai(&of(&[1, 0])).is_ok());
        for bad in [
            of(&[0]),
            of(&[0, 1, 2]),
            of(&[0, 0]),
            of(&[1, 2]),
            json!({}),
            json!({ "data": [{ "embedding": [] }, { "embedding": [1] }] }),
            json!({ "data": [{ "embedding": ["x"] }, { "embedding": [1] }] }),
            json!({ "data": [{ "embedding": [1e300] }, { "embedding": [1] }] }),
        ] {
            let e = openai(&bad).unwrap_err();
            assert!(matches!(e, TranslateError::Malformed(_)), "{bad}: {e:?}");
        }
    }

    #[test]
    fn reads_geminis_answer() {
        let t = target(ProviderKind::Gemini);
        let body = br#"{"embeddings":[{"values":[0.5,1]},{"values":[2,3]}],"usageMetadata":{"promptTokenCount":4}}"#;
        let answer = parse_response(&t, &two(), 200, body).unwrap();
        assert_eq!(answer.vectors, [[0.5, 1.0], [2.0, 3.0]]);
        assert_eq!(answer.model, "embed-1");
        assert_eq!(answer.prompt_tokens, Some(4));

        let body = br#"{"embeddings":[{"values":[0.5]},{"values":[2]}]}"#;
        let answer = parse_response(&t, &two(), 200, body).unwrap();
        assert_eq!(answer.prompt_tokens, None);
        let body = br#"{"embeddings":[{"values":[0.5]}]}"#;
        assert!(parse_response(&t, &two(), 200, body).is_err());
    }

    #[test]
    fn an_error_status_is_the_providers_error() {
        let body = br#"{"error":{"message":"slow down"}}"#;
        let e = parse_response(&target(ProviderKind::OpenAi), &two(), 429, body).unwrap_err();
        assert!(
            matches!(&e, TranslateError::Provider { status: 429, message, .. } if message == "slow down"),
            "{e:?}"
        );
    }

    #[test]
    fn writes_numbers_and_base64() {
        let mut answer = EmbeddingsResponse {
            model: "m".into(),
            vectors: vec![vec![0.1, -2.0], vec![1.0]],
            prompt_tokens: Some(3),
        };
        let text = |a: &EmbeddingsResponse, e| String::from_utf8(write_response(a, e).unwrap());
        assert_eq!(
            text(&answer, Encoding::Float).unwrap(),
            r#"{"object":"list","data":[{"object":"embedding","index":0,"embedding":[0.1,-2.0]},{"object":"embedding","index":1,"embedding":[1.0]}],"model":"m","usage":{"prompt_tokens":3,"total_tokens":3}}"#
        );
        answer.prompt_tokens = None;
        // 0.1 is cdcccc3d, -2 is 000000c0 and 1 is 0000803f in little-endian bytes.
        assert_eq!(
            text(&answer, Encoding::Base64).unwrap(),
            r#"{"object":"list","data":[{"object":"embedding","index":0,"embedding":"zczMPQAAAMA="},{"object":"embedding","index":1,"embedding":"AACAPw=="}],"model":"m"}"#
        );
    }

    #[test]
    fn base64_matches_the_vectors_of_rfc_4648() {
        for (plain, coded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(plain.as_bytes()), coded);
        }
    }
}
