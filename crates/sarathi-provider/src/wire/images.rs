// Derived from Ultrafast Gateway @ c9c3eaf (MIT); see PROVENANCE.md
// SPDX-License-Identifier: Apache-2.0
//! Image generation: OpenAI's request and answer for the clients of a
//! server, and what OpenAI and Azure take and give. Only the fields OpenAI
//! documents for `POST /v1/images/generations` are passed on; an answer that
//! comes in parts (`stream`, `partial_images`) is not.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::error::TranslateError;
use super::ingress::{MAX_REQUEST_BYTES, invalid, json_error, reject_unknown};
use super::provider::{HttpRequest, ProviderKind, Target, openai_post, provider_error, saturate};

/// The longest prompt in characters; OpenAI's limit for the GPT image models.
pub const MAX_PROMPT_CHARS: usize = 32_000;

/// The most images in one request; OpenAI's limit.
pub const MAX_IMAGES: u32 = 10;

/// What to draw. A field that is `None` is left to the provider.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImageRequest {
    /// The model.
    pub model: String,
    /// What the image shows.
    pub prompt: String,
    /// How many images, 1 to [`MAX_IMAGES`].
    pub n: Option<u32>,
    /// The size, such as `1024x1024`.
    pub size: Option<String>,
    /// The quality, such as `high`.
    pub quality: Option<String>,
    /// `transparent`, `opaque` or `auto`.
    pub background: Option<String>,
    /// `png`, `jpeg` or `webp`.
    pub output_format: Option<String>,
    /// The compression of `jpeg` and `webp` in percent, 0 to 100.
    pub output_compression: Option<u32>,
    /// `low` or `auto`.
    pub moderation: Option<String>,
    /// `url` or `b64_json`; the `gpt-image` models refuse it and always answer base64.
    pub response_format: Option<String>,
    /// `vivid` or `natural`; the `gpt-image` models refuse it.
    pub style: Option<String>,
    /// The provider's id for the end user.
    pub user: Option<String>,
}

impl ImageRequest {
    /// A request for an image of `prompt`, with the provider's defaults.
    #[must_use]
    pub fn new(model: impl Into<String>, prompt: impl Into<String>) -> Self {
        Self {
            model: model.into(),
            prompt: prompt.into(),
            n: None,
            size: None,
            quality: None,
            background: None,
            output_format: None,
            output_compression: None,
            moderation: None,
            response_format: None,
            style: None,
            user: None,
        }
    }

    /// The limits that hold for every provider.
    fn check(&self) -> Result<(), TranslateError> {
        if self.prompt.is_empty() {
            return Err(invalid("prompt must not be empty"));
        }
        if self.prompt.chars().count() > MAX_PROMPT_CHARS {
            return Err(invalid(&format!(
                "prompt must have at most {MAX_PROMPT_CHARS} characters"
            )));
        }
        if self.n.is_some_and(|n| !(1..=MAX_IMAGES).contains(&n)) {
            return Err(invalid(&format!("n must be between 1 and {MAX_IMAGES}")));
        }
        if self.output_compression.is_some_and(|c| c > 100) {
            return Err(invalid("output_compression must be between 0 and 100"));
        }
        one_of(
            "background",
            self.background.as_deref(),
            &["transparent", "opaque", "auto"],
        )?;
        one_of(
            "output_format",
            self.output_format.as_deref(),
            &["png", "jpeg", "webp"],
        )?;
        one_of("moderation", self.moderation.as_deref(), &["low", "auto"])?;
        one_of(
            "response_format",
            self.response_format.as_deref(),
            &["url", "b64_json"],
        )?;
        one_of("style", self.style.as_deref(), &["vivid", "natural"])
    }
}

fn one_of(name: &str, value: Option<&str>, allowed: &[&str]) -> Result<(), TranslateError> {
    match value {
        Some(v) if !allowed.contains(&v) => Err(invalid(&format!(
            "{name} must be one of {}",
            allowed.join(", ")
        ))),
        _ => Ok(()),
    }
}

/// One image: `b64_json`, `url` or both.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Image {
    /// The file in base64.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub b64_json: Option<String>,
    /// Where the file is, for a limited time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The prompt the provider used instead of the one it was given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revised_prompt: Option<String>,
}

/// The images, at least one, and what the provider says about them.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct ImageResponse {
    /// When they were made, in seconds since 1970.
    pub created: Option<u64>,
    /// The images.
    pub images: Vec<Image>,
    /// The background that was used.
    pub background: Option<String>,
    /// The format of the files.
    pub output_format: Option<String>,
    /// The quality that was used.
    pub quality: Option<String>,
    /// The size of the images.
    pub size: Option<String>,
    /// The token counts; `None` when the provider did not report them.
    pub usage: Option<ImageUsage>,
}

/// The token counts of an [`ImageResponse`]. A count that was not reported is `None`.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct ImageUsage {
    /// Tokens of the prompt.
    pub input_tokens: Option<u32>,
    /// Tokens of the images.
    pub output_tokens: Option<u32>,
    /// The provider's split of the input tokens, as it came.
    pub input_tokens_details: Option<Map<String, Value>>,
}

impl ProviderKind {
    /// Whether [`build_request`] can ask this provider for images.
    #[must_use]
    pub fn supports_images(self) -> bool {
        matches!(self, ProviderKind::OpenAi | ProviderKind::Azure)
    }
}

fn not_supported(kind: ProviderKind) -> TranslateError {
    TranslateError::Unsupported(format!("{} targets make no images", kind.as_str()))
}

#[derive(Deserialize)]
struct WireRequest {
    model: String,
    prompt: String,
    #[serde(default)]
    n: Option<u32>,
    #[serde(default)]
    size: Option<String>,
    #[serde(default)]
    quality: Option<String>,
    #[serde(default)]
    background: Option<String>,
    #[serde(default)]
    output_format: Option<String>,
    #[serde(default)]
    output_compression: Option<u32>,
    #[serde(default)]
    moderation: Option<String>,
    #[serde(default)]
    response_format: Option<String>,
    #[serde(default)]
    style: Option<String>,
    #[serde(default)]
    user: Option<String>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

/// Reads the body of a client's request.
///
/// # Errors
/// `InvalidRequest` for a body that is too large, is not JSON, does not have
/// the shape of the format or holds a value out of range; `Unsupported` for
/// `stream: true` and for fields that are not known here.
pub fn parse_request(body: &[u8]) -> Result<ImageRequest, TranslateError> {
    if body.len() > MAX_REQUEST_BYTES {
        return Err(invalid(&format!(
            "the request body is larger than {MAX_REQUEST_BYTES} bytes"
        )));
    }
    let mut wire: WireRequest = serde_json::from_slice(body).map_err(|e| json_error(&e))?;
    // `stream: false` asks for what is done anyway.
    if wire.extra.get("stream") == Some(&Value::Bool(false)) {
        wire.extra.remove("stream");
    }
    reject_unknown(&wire.extra, &[])?;
    if wire.model.is_empty() {
        return Err(invalid("model must not be empty"));
    }
    let request = ImageRequest {
        model: wire.model,
        prompt: wire.prompt,
        n: wire.n,
        size: wire.size,
        quality: wire.quality,
        background: wire.background,
        output_format: wire.output_format,
        output_compression: wire.output_compression,
        moderation: wire.moderation,
        response_format: wire.response_format,
        style: wire.style,
        user: wire.user,
    };
    request.check()?;
    Ok(request)
}

#[derive(Serialize)]
struct Answer<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    created: Option<u64>,
    data: &'a [Image],
    #[serde(skip_serializing_if = "Option::is_none")]
    background: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    output_format: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    quality: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    usage: Option<AnswerUsage<'a>>,
}

#[derive(Serialize)]
struct AnswerUsage<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    input_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    output_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    total_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    input_tokens_details: Option<&'a Map<String, Value>>,
}

/// Writes the answer to a client. What the provider did not report is left
/// out; the total is there when both of its parts are.
///
/// # Errors
/// `Malformed` when the answer cannot be written as JSON.
pub fn write_response(response: &ImageResponse) -> Result<Vec<u8>, TranslateError> {
    let answer = Answer {
        created: response.created,
        data: &response.images,
        background: response.background.as_deref(),
        output_format: response.output_format.as_deref(),
        quality: response.quality.as_deref(),
        size: response.size.as_deref(),
        usage: response.usage.as_ref().map(|u| AnswerUsage {
            input_tokens: u.input_tokens,
            output_tokens: u.output_tokens,
            total_tokens: u
                .input_tokens
                .zip(u.output_tokens)
                .map(|(input, output)| input.saturating_add(output)),
            input_tokens_details: u.input_tokens_details.as_ref(),
        }),
    };
    serde_json::to_vec(&answer).map_err(|e| TranslateError::Malformed(e.to_string()))
}

/// The request for `target`.
///
/// # Errors
/// `Unsupported` for a provider without image generation, `InvalidRequest`
/// for a value out of range, a field the model refuses, or a target that
/// lacks a part of its address.
pub fn build_request(target: &Target, req: &ImageRequest) -> Result<HttpRequest, TranslateError> {
    let Some(http) = openai_post(target, "images/generations") else {
        return Err(not_supported(target.kind));
    };
    let mut http = http?;
    req.check()?;
    // An Azure deployment is often named after its model.
    let gpt_image = [Some(target.model.as_str()), target.deployment.as_deref()]
        .into_iter()
        .flatten()
        .any(|name| name.starts_with("gpt-image"));
    if gpt_image {
        if req.response_format.is_some() {
            return Err(invalid(
                "gpt-image models take no response_format; they always answer base64",
            ));
        }
        if req.style.is_some() {
            return Err(invalid("gpt-image models take no style"));
        }
    }
    let mut body = Map::new();
    body.insert("prompt".into(), json!(req.prompt));
    // Azure's address names the deployment instead.
    if target.kind == ProviderKind::OpenAi {
        body.insert("model".into(), json!(target.model));
    }
    for (name, value) in [
        ("size", &req.size),
        ("quality", &req.quality),
        ("background", &req.background),
        ("output_format", &req.output_format),
        ("moderation", &req.moderation),
        ("response_format", &req.response_format),
        ("style", &req.style),
        ("user", &req.user),
    ] {
        if let Some(value) = value {
            body.insert(name.into(), json!(value));
        }
    }
    for (name, value) in [("n", req.n), ("output_compression", req.output_compression)] {
        if let Some(value) = value {
            body.insert(name.into(), json!(value));
        }
    }
    http.body = serde_json::to_vec(&body).map_err(|e| invalid(&e.to_string()))?;
    Ok(http)
}

#[derive(Deserialize)]
struct ProviderAnswer {
    data: Vec<Image>,
    #[serde(default)]
    created: Option<u64>,
    #[serde(default)]
    background: Option<String>,
    #[serde(default)]
    output_format: Option<String>,
    #[serde(default)]
    quality: Option<String>,
    #[serde(default)]
    size: Option<String>,
    #[serde(default)]
    usage: Option<ProviderUsage>,
}

#[derive(Deserialize)]
struct ProviderUsage {
    #[serde(default)]
    input_tokens: Option<u64>,
    #[serde(default)]
    output_tokens: Option<u64>,
    #[serde(default)]
    input_tokens_details: Option<Map<String, Value>>,
}

/// Reads the answer of a provider of this `kind`.
///
/// # Errors
/// `Provider` for an error status, `Malformed` for an answer without images
/// or with one that has no content, `Unsupported` for a provider without
/// image generation.
pub fn parse_response(
    kind: ProviderKind,
    status: u16,
    body: &[u8],
) -> Result<ImageResponse, TranslateError> {
    if !kind.supports_images() {
        return Err(not_supported(kind));
    }
    if status >= 400 {
        return Err(provider_error(status, body));
    }
    let answer: ProviderAnswer =
        serde_json::from_slice(body).map_err(|e| TranslateError::Malformed(e.to_string()))?;
    if answer.data.is_empty() {
        return Err(TranslateError::Malformed("the answer has no images".into()));
    }
    let empty = |i: &Image| i.b64_json.is_none() && i.url.is_none();
    if answer.data.iter().any(empty) {
        return Err(TranslateError::Malformed("an image has no content".into()));
    }
    Ok(ImageResponse {
        created: answer.created,
        images: answer.data,
        background: answer.background,
        output_format: answer.output_format,
        quality: answer.quality,
        size: answer.size,
        usage: answer.usage.map(|u| ImageUsage {
            input_tokens: u.input_tokens.map(saturate),
            output_tokens: u.output_tokens.map(saturate),
            input_tokens_details: u.input_tokens_details,
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "marker-secret-key";

    fn target(kind: ProviderKind, model: &str) -> Target {
        Target::new(kind, "https://h.example/", Some(KEY.into()), model)
    }

    fn azure(deployment: &str) -> Target {
        let mut target = target(ProviderKind::Azure, "img");
        target.deployment = Some(deployment.into());
        target.api_version = Some("2025-04-01-preview".into());
        target
    }

    fn full() -> ImageRequest {
        parse_request(
            br#"{"model":"p/img","prompt":"a cat","n":2,"size":"1024x1024","quality":"high",
            "background":"transparent","output_format":"webp","output_compression":50,
            "moderation":"low","response_format":"b64_json","style":"vivid","user":"u"}"#,
        )
        .unwrap()
    }

    fn body(r: &HttpRequest) -> Value {
        serde_json::from_slice(&r.body).unwrap()
    }

    #[test]
    fn every_documented_field_is_read() {
        let mut want = ImageRequest::new("p/img", "a cat");
        want.n = Some(2);
        want.size = Some("1024x1024".into());
        want.quality = Some("high".into());
        want.background = Some("transparent".into());
        want.output_format = Some("webp".into());
        want.output_compression = Some(50);
        want.moderation = Some("low".into());
        want.response_format = Some("b64_json".into());
        want.style = Some("vivid".into());
        want.user = Some("u".into());
        assert_eq!(full(), want);
        assert_eq!(
            parse_request(br#"{"model":"m","prompt":"x"}"#).unwrap(),
            ImageRequest::new("m", "x")
        );
    }

    #[test]
    fn values_out_of_range_are_invalid() {
        let long = format!(
            r#"{{"model":"m","prompt":"{}"}}"#,
            "x".repeat(MAX_PROMPT_CHARS + 1)
        );
        let field = |f: &str| format!(r#"{{"model":"m","prompt":"x",{f}}}"#);
        for bad in [
            "nope".into(),
            r#"{"model":"m","prompt":""}"#.into(),
            r#"{"model":"","prompt":"x"}"#.into(),
            r#"{"model":"m"}"#.into(),
            r#"{"prompt":"x"}"#.into(),
            long,
            field(r#""n":0"#),
            field(r#""n":11"#),
            field(r#""n":-1"#),
            field(r#""output_compression":101"#),
            field(r#""background":"red""#),
            field(r#""output_format":"gif""#),
            field(r#""response_format":"binary""#),
            field(r#""moderation":"high""#),
            field(r#""style":"wild""#),
        ] {
            let e = parse_request(bad.as_bytes()).unwrap_err();
            assert!(matches!(e, TranslateError::InvalidRequest(_)), "{e:?}");
        }
        let longest = format!(
            r#"{{"model":"m","prompt":"{}"}}"#,
            "é".repeat(MAX_PROMPT_CHARS)
        );
        assert!(parse_request(longest.as_bytes()).is_ok());
    }

    #[test]
    fn a_body_over_the_size_limit_is_refused_unread() {
        let e = parse_request(&vec![b' '; MAX_REQUEST_BYTES + 1]).unwrap_err();
        assert!(
            matches!(&e, TranslateError::InvalidRequest(m) if m.contains("larger")),
            "{e:?}"
        );
    }

    #[test]
    fn unknown_fields_are_unsupported_unless_they_ask_for_nothing() {
        for extra in [r#""stream":true"#, r#""partial_images":2"#, r#""foo":1"#] {
            let bad = format!(r#"{{"model":"m","prompt":"x",{extra}}}"#);
            let e = parse_request(bad.as_bytes()).unwrap_err();
            assert!(matches!(e, TranslateError::Unsupported(_)), "{e:?}");
        }
        parse_request(br#"{"model":"m","prompt":"x","stream":false,"size":null,"foo":null}"#)
            .unwrap();
    }

    #[test]
    fn an_openai_request_is_the_documented_body() {
        let target = target(ProviderKind::OpenAi, "img");
        let out = build_request(&target, &full()).unwrap();
        assert_eq!(out.method, "POST");
        assert_eq!(out.url, "https://h.example/images/generations");
        let key = ("authorization".to_string(), format!("Bearer {KEY}"));
        assert!(out.headers.contains(&key));
        assert_eq!(
            body(&out),
            json!({
                "model": "img", "prompt": "a cat", "n": 2, "size": "1024x1024",
                "quality": "high", "background": "transparent", "output_format": "webp",
                "output_compression": 50, "moderation": "low",
                "response_format": "b64_json", "style": "vivid", "user": "u"
            })
        );
        let out = build_request(&target, &ImageRequest::new("p/img", "x")).unwrap();
        assert_eq!(body(&out), json!({ "model": "img", "prompt": "x" }));
    }

    #[test]
    fn an_azure_request_names_the_deployment_and_leaves_out_the_model() {
        let out = build_request(&azure("my img"), &full()).unwrap();
        assert_eq!(
            out.url,
            "https://h.example/openai/deployments/my%20img/images/generations\
             ?api-version=2025-04-01-preview"
        );
        assert!(out.headers.contains(&("api-key".into(), KEY.into())));
        assert_eq!(body(&out).get("model"), None);
        assert_eq!(body(&out)["prompt"], "a cat");
        let e = build_request(&target(ProviderKind::Azure, "img"), &full()).unwrap_err();
        assert!(matches!(e, TranslateError::InvalidRequest(_)), "{e:?}");
        assert!(!e.to_string().contains(KEY), "{e}");
    }

    #[test]
    fn gpt_image_models_take_no_response_format_and_no_style() {
        for target in [
            target(ProviderKind::OpenAi, "gpt-image-1"),
            target(ProviderKind::OpenAi, "gpt-image-1-mini"),
            azure("gpt-image-1"),
        ] {
            let plain = ImageRequest::new("m", "x");
            assert!(build_request(&target, &plain).is_ok());
            let mut format = plain.clone();
            format.response_format = Some("b64_json".into());
            let mut style = plain;
            style.style = Some("vivid".into());
            for req in [format, style] {
                let e = build_request(&target, &req).unwrap_err();
                assert!(matches!(e, TranslateError::InvalidRequest(_)), "{e:?}");
            }
        }
        assert!(build_request(&target(ProviderKind::OpenAi, "dall-e-3"), &full()).is_ok());
    }

    #[test]
    fn a_request_made_in_code_is_checked_too() {
        let mut many = ImageRequest::new("m", "x");
        many.n = Some(MAX_IMAGES + 1);
        for bad in [many, ImageRequest::new("m", "")] {
            let e = build_request(&target(ProviderKind::OpenAi, "img"), &bad).unwrap_err();
            assert!(matches!(e, TranslateError::InvalidRequest(_)), "{e:?}");
        }
    }

    #[test]
    fn other_providers_make_no_images() {
        for kind in [
            ProviderKind::Anthropic,
            ProviderKind::Gemini,
            ProviderKind::Responses,
        ] {
            assert!(!kind.supports_images());
            for e in [
                build_request(&target(kind, "img"), &full()).unwrap_err(),
                parse_response(kind, 200, b"{}").unwrap_err(),
            ] {
                assert!(
                    matches!(&e, TranslateError::Unsupported(m) if m.contains(kind.as_str())),
                    "{e:?}"
                );
            }
        }
    }

    #[test]
    fn an_answer_goes_through_without_what_is_not_documented() {
        let wire = json!({
            "created": 1_700_000_000, "size": "1024x1024", "quality": "high",
            "background": "opaque", "output_format": "png", "junk": 1,
            "data": [
                { "b64_json": "AAAA", "revised_prompt": "r", "junk": 2 },
                { "url": "https://i/x.png", "b64_json": null }
            ],
            "usage": { "input_tokens": 10, "output_tokens": 4000, "total_tokens": 4010,
                "input_tokens_details": { "text_tokens": 10, "image_tokens": 0 } }
        });
        let r = parse_response(ProviderKind::OpenAi, 200, wire.to_string().as_bytes()).unwrap();
        assert_eq!(r.images.len(), 2);
        let written: Value = serde_json::from_slice(&write_response(&r).unwrap()).unwrap();
        assert_eq!(
            written,
            json!({
                "created": 1_700_000_000, "size": "1024x1024", "quality": "high",
                "background": "opaque", "output_format": "png",
                "data": [
                    { "b64_json": "AAAA", "revised_prompt": "r" },
                    { "url": "https://i/x.png" }
                ],
                "usage": { "input_tokens": 10, "output_tokens": 4000, "total_tokens": 4010,
                    "input_tokens_details": { "text_tokens": 10, "image_tokens": 0 } }
            })
        );
    }

    #[test]
    fn what_is_not_reported_is_left_out() {
        let r = parse_response(
            ProviderKind::Azure,
            200,
            br#"{"data":[{"b64_json":"AA"}],"usage":{"output_tokens":7}}"#,
        )
        .unwrap();
        assert_eq!(r.created, None);
        assert_eq!(r.usage.as_ref().unwrap().input_tokens, None);
        let written: Value = serde_json::from_slice(&write_response(&r).unwrap()).unwrap();
        assert_eq!(
            written,
            json!({ "data": [{ "b64_json": "AA" }], "usage": { "output_tokens": 7 } })
        );
        let r = parse_response(ProviderKind::OpenAi, 200, br#"{"data":[{"url":"u"}]}"#).unwrap();
        assert_eq!(r.usage, None);
    }

    #[test]
    fn errors_and_answers_without_images() {
        let e = parse_response(
            ProviderKind::OpenAi,
            400,
            br#"{"error":{"message":"bad prompt"}}"#,
        )
        .unwrap_err();
        assert!(
            matches!(e, TranslateError::Provider { status: 400, .. }),
            "{e:?}"
        );
        for bad in [
            "nope",
            r#"{"created":1}"#,
            r#"{"data":[]}"#,
            r#"{"data":[{}]}"#,
        ] {
            let e = parse_response(ProviderKind::OpenAi, 200, bad.as_bytes()).unwrap_err();
            assert!(matches!(e, TranslateError::Malformed(_)), "{e:?}");
        }
    }
}
