// SPDX-License-Identifier: Apache-2.0
//! The models a binding can name, and the one caller type a session is built with.

use std::collections::{HashSet, VecDeque};
use std::fmt;
use std::ops::Range;
use std::sync::{Mutex, PoisonError};

use sarathi::agent::ToolDef;
use sarathi::agent::anthropic::{self, AnthropicCaller};
use sarathi::agent::driver::{BoxFuture, CallFailure, ModelCaller, Received, SendContext};
use sarathi::agent::openai::OpenAiCaller;
use sarathi::protocol::{CallId, ErrorKind, RawJson};
use sarathi::provider::{Chain, Client, Endpoint, Slot, Target};
use sarathi::session_log::RequestParts;
use serde_json::{Value, json};

/// Whose API a model is called through.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    /// Anthropic's Messages API.
    Anthropic,
    /// OpenAI's chat completions, or a server that speaks them.
    OpenAi,
}

/// A model's settings. They hold the key, so `Debug` leaves it out; each session gets a caller of its own.
#[derive(Clone)]
pub struct Model(Kind);

#[derive(Clone)]
enum Kind {
    Hosted {
        provider: Provider,
        name: String,
        key: String,
        max_tokens: u32,
        base_url: Option<String>,
    },
    Scripted(Vec<RawJson>),
}

/// A model's settings are not usable.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ModelError(String);

impl Model {
    /// The model `name` of `provider`, at its public address unless `base_url` is given.
    ///
    /// # Errors
    /// The name or the key is empty.
    pub fn hosted(
        provider: Provider,
        name: impl Into<String>,
        key: impl Into<String>,
        max_tokens: u32,
        base_url: Option<String>,
    ) -> Result<Self, ModelError> {
        let (name, key) = (name.into(), key.into());
        if name.is_empty() {
            return Err(ModelError("the model needs a name".to_owned()));
        }
        // A local server that speaks OpenAI's protocol often has no key.
        if key.is_empty() && base_url.is_none() {
            return Err(ModelError("the model needs an API key".to_owned()));
        }
        Ok(Self(Kind::Hosted {
            provider,
            name,
            key,
            max_tokens,
            base_url,
        }))
    }

    /// A model that gives `replies` in order and then fails, for tests: no key, no network. A reply is a string (its
    /// text), one content block, or a list of blocks in the Anthropic form; a `tool_use` block without an `id` gets
    /// one. Every session starts the script again.
    ///
    /// # Errors
    /// A reply has another shape; the message names it by its place.
    pub fn scripted(replies: Vec<Value>) -> Result<Self, ModelError> {
        let replies = replies.into_iter().enumerate();
        let replies: Vec<_> = replies
            .map(|(at, reply)| blocks(at, reply))
            .collect::<Result<_, _>>()?;
        let mut ids = replies
            .iter()
            .flatten()
            .filter_map(|block| block.get("id")?.as_str().map(str::to_owned))
            .collect();
        let answers = replies.into_iter().enumerate();
        let answers: Result<_, _> = answers.map(|(at, b)| answer(at, b, &mut ids)).collect();
        answers.map(|a| Self(Kind::Scripted(a)))
    }

    pub(crate) fn caller(&self) -> Result<Caller, ModelError> {
        match &self.0 {
            Kind::Hosted {
                provider,
                name,
                key,
                max_tokens,
                base_url,
            } => hosted(*provider, name, key, *max_tokens, base_url.as_deref()),
            Kind::Scripted(answers) => Ok(Caller(Inner::Scripted(Mutex::new(
                answers.iter().cloned().collect(),
            )))),
        }
    }
}

impl fmt::Debug for Model {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Kind::Hosted {
                provider,
                name,
                max_tokens,
                ..
            } => f
                .debug_struct("Model")
                .field("provider", provider)
                .field("name", name)
                .field("max_tokens", max_tokens)
                .finish_non_exhaustive(),
            Kind::Scripted(answers) => write!(f, "Model(scripted, {} replies)", answers.len()),
        }
    }
}

fn hosted(
    provider: Provider,
    name: &str,
    key: &str,
    max_tokens: u32,
    base_url: Option<&str>,
) -> Result<Caller, ModelError> {
    let target = match (provider, base_url) {
        (Provider::Anthropic, None) => Target::anthropic(key),
        (Provider::Anthropic, Some(url)) => Target::anthropic(key).with_base_url(url),
        (Provider::OpenAi, None) => Target::openai(key),
        (Provider::OpenAi, Some(url)) => Target::openai_compatible(url, key),
    };
    let client = Client::new(target).map_err(|e| ModelError(e.to_string()))?;
    let chain =
        Chain::new(vec![Slot::new(name, client, name)]).map_err(|e| ModelError(e.to_string()))?;
    let failed = |e: CallFailure| ModelError(e.detail.into());
    Ok(Caller(match provider {
        Provider::Anthropic => {
            Inner::Anthropic(AnthropicCaller::new(chain, max_tokens).map_err(failed)?)
        }
        Provider::OpenAi => Inner::OpenAi(OpenAiCaller::new(chain, max_tokens).map_err(failed)?),
    }))
}

fn wrong(at: usize, what: &str) -> ModelError {
    ModelError(format!("reply {at} of the script {what}"))
}

/// The content blocks of the scripted reply at place `at`.
fn blocks(at: usize, reply: Value) -> Result<Vec<Value>, ModelError> {
    match reply {
        Value::String(text) => Ok(vec![json!({"type": "text", "text": text})]),
        Value::Object(_) => Ok(vec![reply]),
        Value::Array(blocks) if !blocks.is_empty() => Ok(blocks),
        _ => Err(wrong(at, "is not a string, a block or a list of blocks")),
    }
}

/// The answer body of the scripted reply at place `at`. `ids` are the ids in use; a call without one gets another.
fn answer(
    at: usize,
    mut blocks: Vec<Value>,
    ids: &mut HashSet<String>,
) -> Result<RawJson, ModelError> {
    let wrong = |what: &str| wrong(at, what);
    let mut calls = false;
    for (n, block) in blocks.iter_mut().enumerate() {
        let Some(fields) = block.as_object_mut() else {
            return Err(wrong("has a block that is not an object"));
        };
        let kind = fields.get("type").and_then(Value::as_str);
        if kind == Some("tool_use") {
            calls = true;
            if !fields.get("name").is_some_and(Value::is_string) {
                return Err(wrong("has a tool_use block without a name"));
            }
            fields.entry("id").or_insert_with(|| {
                let mut id = format!("toolu_{at}_{n}");
                while !ids.insert(id.clone()) {
                    id.push('_');
                }
                json!(id)
            });
            fields.entry("input").or_insert_with(|| json!({}));
        } else if kind == Some("text") && !fields.get("text").is_some_and(Value::is_string) {
            // The driver would read it as no text.
            return Err(wrong("has a text block without text"));
        } else if kind.is_none() {
            return Err(wrong("has a block without a type"));
        }
    }
    let body = json!({
        "id": format!("msg_{at}"), "type": "message", "role": "assistant", "model": "scripted",
        "content": blocks, "stop_reason": if calls { "tool_use" } else { "end_turn" },
        "usage": {"input_tokens": 0, "output_tokens": 0},
    });
    let body = RawJson::from_string(body.to_string()).map_err(|e| wrong(&e.to_string()))?;
    // Read once here, so a block the driver could not read fails now and not in the middle of a turn.
    anthropic::answer(&body).map_err(|e| wrong(&format!("cannot be read: {}", e.detail)))?;
    Ok(body)
}

/// The caller of any [`Model`]: a session has one type whatever its model is.
#[derive(Debug)]
pub struct Caller(Inner);

#[derive(Debug)]
enum Inner {
    Anthropic(AnthropicCaller),
    OpenAi(OpenAiCaller),
    Scripted(Mutex<VecDeque<RawJson>>),
}

/// A request of any of the callers.
#[derive(Debug)]
pub struct Prepared(Request);

#[derive(Debug)]
enum Request {
    Anthropic(<AnthropicCaller as ModelCaller>::Prepared),
    OpenAi(<OpenAiCaller as ModelCaller>::Prepared),
    Scripted,
}

impl ModelCaller for Caller {
    type Prepared = Prepared;

    fn protocol(&self) -> &str {
        match &self.0 {
            Inner::Anthropic(c) => c.protocol(),
            Inner::OpenAi(c) => c.protocol(),
            Inner::Scripted(_) => anthropic::PROTOCOL,
        }
    }

    fn params(&self) -> RawJson {
        match &self.0 {
            Inner::Anthropic(c) => c.params(),
            Inner::OpenAi(c) => c.params(),
            Inner::Scripted(_) => {
                RawJson::from_string(r#"{"model":"scripted","max_tokens":1024}"#.to_owned())
                    .unwrap_or_else(|_| RawJson::null())
            }
        }
    }

    fn render_tools(&self, tools: &[ToolDef]) -> Result<Option<RawJson>, CallFailure> {
        match &self.0 {
            Inner::Anthropic(c) => c.render_tools(tools),
            Inner::OpenAi(c) => c.render_tools(tools),
            Inner::Scripted(_) => anthropic::render_tools(tools),
        }
    }

    fn result_block(&self, call: &CallId, content: &RawJson, is_error: bool) -> RawJson {
        match &self.0 {
            Inner::Anthropic(c) => c.result_block(call, content, is_error),
            Inner::OpenAi(c) => c.result_block(call, content, is_error),
            Inner::Scripted(_) => anthropic::result_block(call, content, is_error),
        }
    }

    fn prepare(&self, parts: &RequestParts<'_>) -> Result<(Vec<u8>, Prepared), CallFailure> {
        let (body, request) = match &self.0 {
            Inner::Anthropic(c) => {
                let (body, request) = c.prepare(parts)?;
                (body, Request::Anthropic(request))
            }
            Inner::OpenAi(c) => {
                let (body, request) = c.prepare(parts)?;
                (body, Request::OpenAi(request))
            }
            Inner::Scripted(_) => {
                let request = anthropic::request(parts)
                    .map_err(|e| CallFailure::new(ErrorKind::Upstream, e))?;
                (request.body(Endpoint::Messages), Request::Scripted)
            }
        };
        Ok((body, Prepared(request)))
    }

    fn send(
        &self,
        request: Prepared,
        cx: SendContext,
    ) -> BoxFuture<'_, Result<Received, CallFailure>> {
        match (&self.0, request.0) {
            (Inner::Anthropic(c), Request::Anthropic(request)) => c.send(request, cx),
            (Inner::OpenAi(c), Request::OpenAi(request)) => c.send(request, cx),
            (Inner::Scripted(answers), Request::Scripted) => {
                let next = answers
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .pop_front();
                Box::pin(std::future::ready(match next {
                    Some(body) => anthropic::answer(&body),
                    None => Err(CallFailure::new(
                        ErrorKind::Upstream,
                        "the scripted model has no more replies",
                    )),
                }))
            }
            _ => Box::pin(std::future::ready(Err(CallFailure::new(
                ErrorKind::InvalidRequest,
                "the request was prepared by another model",
            )))),
        }
    }

    fn read(&self, body: &RawJson, content: Range<u32>) -> Result<Received, CallFailure> {
        match &self.0 {
            Inner::Anthropic(c) => c.read(body, content),
            Inner::OpenAi(c) => c.read(body, content),
            Inner::Scripted(_) => {
                let mut received = anthropic::answer(body)?;
                received.content = content;
                Ok(received)
            }
        }
    }

    fn count_tokens(
        &self,
        parts: &RequestParts<'_>,
    ) -> Option<BoxFuture<'_, Result<u64, CallFailure>>> {
        match &self.0 {
            Inner::Anthropic(c) => c.count_tokens(parts),
            Inner::OpenAi(c) => c.count_tokens(parts),
            Inner::Scripted(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_is_not_in_debug() {
        let model = Model::hosted(Provider::Anthropic, "m", "sk-secret", 100, None).unwrap();
        assert!(!format!("{model:?}").contains("sk-secret"));
        assert!(!format!("{:?}", model.caller().unwrap()).contains("sk-secret"));
    }

    #[test]
    fn a_hosted_model_needs_a_name_and_a_key() {
        assert!(Model::hosted(Provider::OpenAi, "", "k", 1, None).is_err());
        assert!(Model::hosted(Provider::OpenAi, "m", "", 1, None).is_err());
        let local = Some("http://localhost:8080/v1".to_owned());
        assert!(Model::hosted(Provider::OpenAi, "m", "", 1, local).is_ok());
    }

    #[test]
    fn a_reply_of_another_shape_is_refused_by_place() {
        for bad in [json!(3), json!([]), json!([1]), json!({"text": "x"})] {
            let error = Model::scripted(vec![json!("ok"), bad]).unwrap_err();
            assert!(error.to_string().starts_with("reply 1 "), "{error}");
        }
        assert!(Model::scripted(vec![json!({"type": "tool_use"})]).is_err());
    }

    #[test]
    fn a_block_the_driver_cannot_read_is_refused_by_place() {
        let call = |id, input| json!({"type": "tool_use", "name": "t", "id": id, "input": input});
        for bad in [
            call(json!(7), json!({})),
            call(json!("a"), json!(null)),
            json!({"type": "text", "text": 1}),
        ] {
            let error = Model::scripted(vec![json!("ok"), bad.clone()]).unwrap_err();
            assert!(error.to_string().starts_with("reply 1 "), "{bad}: {error}");
        }
    }

    #[test]
    fn a_made_up_id_is_not_one_of_the_script() {
        let call = json!({"type": "tool_use", "name": "t"});
        let mut named = call.clone();
        named["id"] = json!("toolu_0_0");
        let model = Model::scripted(vec![call, named]).unwrap();
        let Kind::Scripted(answers) = &model.0 else {
            panic!("a script");
        };
        let ids: Vec<_> = answers
            .iter()
            .map(|a| serde_json::from_str::<Value>(a.as_str()).unwrap()["content"][0]["id"].clone())
            .collect();
        assert_eq!(ids, [json!("toolu_0_0_"), json!("toolu_0_0")]);
    }
}
