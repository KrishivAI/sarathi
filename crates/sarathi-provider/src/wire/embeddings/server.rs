// Derived from Ultrafast Gateway @ c9c3eaf (MIT); see PROVENANCE.md
// SPDX-License-Identifier: Apache-2.0
//! The client side of a server: OpenAI's embeddings request read, its answer written. Text input only.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{EmbeddingsRequest, EmbeddingsResponse, check_input};
use crate::wire::error::TranslateError;
use crate::wire::ingress::{MAX_REQUEST_BYTES, invalid, json_error, note_ignored, reject_unknown};

/// The most texts in one request; OpenAI's limit.
pub const MAX_INPUTS: usize = 2048;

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

/// A client's request, read by [`parse_request`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ParsedRequest {
    /// What to ask a provider.
    pub request: EmbeddingsRequest,
    /// How the client wants the vectors written. Providers are always asked for numbers.
    pub encoding: Encoding,
    /// The fields of the client's request that have no place here.
    pub dropped: Vec<String>,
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
pub fn parse_request(body: &[u8]) -> Result<ParsedRequest, TranslateError> {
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
                .collect::<Result<Vec<_>, _>>()?
        }
        _ => return Err(text_only()),
    };
    let mut request = EmbeddingsRequest::new(wire.model, input);
    request.dimensions = wire.dimensions;
    check_input(&request)?;
    Ok(ParsedRequest {
        request,
        encoding,
        dropped,
    })
}

fn text_only() -> TranslateError {
    TranslateError::Unsupported("input must be a text or a list of texts".into())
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_one_text_and_a_list() {
        let one = parse_request(br#"{"model":"m","input":"hi"}"#).unwrap();
        assert_eq!(one.request, EmbeddingsRequest::new("m", ["hi"]));
        assert_eq!((one.encoding, one.dropped), (Encoding::Float, Vec::new()));
        let many = parse_request(
            br#"{"model":"m","input":["a","b"],"dimensions":256,"encoding_format":"base64","user":"u"}"#,
        )
        .unwrap();
        assert_eq!(many.request.input, ["a", "b"]);
        assert_eq!(many.request.dimensions, Some(256));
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
