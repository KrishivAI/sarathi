// SPDX-License-Identifier: Apache-2.0
//! The Anthropic Messages API as the driver's model ([`AnthropicCaller`]), and the request assembler it uses.
//!
//! A request is spliced from the log's stored slices ([`request`]): `system` and `tools` from the session prefix,
//! each assistant message as the `content` bytes it was received with (thinking blocks, signatures and unknown
//! blocks included), and each run of tool results as one user message, with any message added at that tool
//! boundary (a steer, a correction) after the results in the same message. The same log gives the same bytes, so a
//! logged request is checked by building it again.
//!
//! With the prompt cache on ([`AnthropicCaller::with_prompt_cache`], stored in the call parameters), the request
//! carries two 5-minute cache breakpoints: one on the last block of the session prefix (the last `system` block, or
//! the last tool when there is no system prompt or it has no block), which every call and every session with the
//! same tools and system prompt shares, and the automatic top-level `cache_control`, which moves with the end of the
//! conversation. A `count_tokens` body takes only the members that endpoint knows, so it leaves the top-level
//! `cache_control` out and keeps the marker on the prefix block; neither changes the count.

use std::collections::BTreeMap;
use std::ops::Range;

use bytes::Bytes;
use sarathi_context::COMPACTION_BETA;
use sarathi_log::{RequestParts, Slice};
use sarathi_protocol::{CallId, ErrorKind, MessageSlice, RawJson, Role, Seq};
use sarathi_provider::wire::native::response::parse;
use sarathi_provider::{
    CallParams, Chain, Endpoint, MessagesRequest, MessagesResponse, SessionPrefix,
};
use serde_json::value::RawValue;

use crate::driver::{BoxFuture, CallFailure, ModelCaller, Received, SendContext};
use crate::price::Price;
use crate::profile::ToolDef;

/// The protocol's name in the session prefix.
pub const PROTOCOL: &str = "anthropic-messages";

/// The `cache_control` of a 5-minute cache breakpoint.
const EPHEMERAL: &str = r#"{"type":"ephemeral"}"#;

/// The Anthropic Messages API through a provider chain (retries, circuit breaker, failover between slots).
///
/// Every slot of the chain serves the same model: the request is hashed before it is sent, so the body must not
/// change between slots. Failover to another model is a protocol switch, which starts a new segment.
#[derive(Debug)]
pub struct AnthropicCaller {
    chain: Chain,
    params: RawJson,
    betas: Vec<String>,
    price: Option<Price>,
}

impl AnthropicCaller {
    /// A caller of the chain's model, answering with at most `max_tokens`.
    ///
    /// # Errors
    /// The chain's slots serve different models.
    pub fn new(chain: Chain, max_tokens: u32) -> Result<Self, CallFailure> {
        let model = chain.primary_model().to_owned();
        if let Some(other) = chain.slots().iter().find(|s| s.model != model) {
            return Err(CallFailure::new(
                ErrorKind::InvalidRequest,
                format!(
                    "slot {} serves {}, not {model}: one chain serves one model",
                    other.name, other.model
                ),
            ));
        }
        Ok(AnthropicCaller {
            chain,
            params: params_value(&model, max_tokens, None, false),
            betas: Vec::new(),
            price: None,
        })
    }

    /// The same caller sending `extra` request members on every call (`thinking`, `output_config`, …), in their
    /// order, bytes unchanged.
    ///
    /// # Errors
    /// `extra` is not an object, repeats a key or names one Sarathi writes.
    pub fn with_extra(mut self, extra: &RawJson) -> Result<Self, CallFailure> {
        let cache = read_params(&self.params).map_err(invalid)?.prompt_cache;
        let p = call_params(&self.params).map_err(invalid)?;
        let params = params_value(p.model(), p.max_tokens(), Some(extra), cache);
        call_params(&params).map_err(invalid)?;
        self.params = params;
        Ok(self)
    }

    /// The same caller with the prompt cache on: a breakpoint after the session prefix and automatic caching of the
    /// conversation (see the module documentation). The setting is part of the call parameters, so it is logged.
    ///
    /// # Errors
    /// The extras already send a top-level `cache_control`.
    pub fn with_prompt_cache(mut self) -> Result<Self, CallFailure> {
        let p = read_params(&self.params).map_err(invalid)?;
        let extra = p
            .extra
            .map(|e| RawJson::from_text(e.get()))
            .transpose()
            .map_err(|e| invalid(e.to_string()))?;
        let params = params_value(&p.model, p.max_tokens, extra.as_ref(), true);
        call_params(&params).map_err(invalid)?;
        self.params = params;
        Ok(self)
    }

    /// The same caller sending these `anthropic-beta` values.
    #[must_use]
    pub fn with_betas(mut self, betas: Vec<String>) -> Self {
        self.betas = betas;
        self
    }

    /// The same caller reporting what each answer costs at `price`. Without it no answer has a cost, and
    /// [`crate::Limits::max_cost_micros`] never ends a turn. An answer read back from the log has none either: it was
    /// paid for before the restart.
    #[must_use]
    pub fn with_price(mut self, price: Price) -> Self {
        self.price = Some(price);
        self
    }
}

impl ModelCaller for AnthropicCaller {
    type Prepared = MessagesRequest;

    fn protocol(&self) -> &str {
        PROTOCOL
    }

    fn params(&self) -> RawJson {
        self.params.clone()
    }

    fn render_tools(&self, tools: &[ToolDef]) -> Result<Option<RawJson>, CallFailure> {
        render_tools(tools)
    }

    fn result_block(&self, call: &CallId, content: &RawJson, is_error: bool) -> RawJson {
        result_block(call, content, is_error)
    }

    fn prepare(&self, parts: &RequestParts<'_>) -> Result<(Vec<u8>, MessagesRequest), CallFailure> {
        let mut req = request(parts).map_err(invalid)?;
        req.betas.clone_from(&self.betas);
        if needs_compaction_beta(parts) && !req.betas.iter().any(|b| b == COMPACTION_BETA) {
            req.betas.push(COMPACTION_BETA.to_owned());
        }
        Ok((req.body(Endpoint::Messages), req))
    }

    fn send(
        &self,
        request: MessagesRequest,
        _cx: SendContext,
    ) -> BoxFuture<'_, Result<Received, CallFailure>> {
        Box::pin(async move {
            let request = &request;
            match self
                .chain
                .run(|slot, _| async move { slot.client.messages(request).await })
                .await
            {
                Ok(answered) => Ok(received(answered.value)?.priced(self.price)),
                Err(failed) => Err(chain_failure(failed)),
            }
        })
    }

    /// `POST /v1/messages/count_tokens` through the chain, with the request [`ModelCaller::prepare`] builds (the same
    /// betas, so the same history check). A failure goes back to the driver, which uses its estimate instead.
    fn count_tokens(
        &self,
        parts: &RequestParts<'_>,
    ) -> Option<BoxFuture<'_, Result<u64, CallFailure>>> {
        let prepared = self.prepare(parts);
        Some(Box::pin(async move {
            let (_, request) = prepared?;
            let request = &request;
            match self
                .chain
                .run(|slot, _| async move { slot.client.count_tokens(request).await })
                .await
            {
                Ok(answered) => Ok(answered.value.input_tokens),
                Err(failed) => Err(chain_failure(failed)),
            }
        }))
    }

    fn read(&self, body: &RawJson, content: Range<u32>) -> Result<Received, CallFailure> {
        let mut r = answer(body)?;
        r.content = content;
        Ok(r)
    }
}

/// A call the chain gave up on, as the driver's failure: the last attempt's error, and the retries before it.
fn chain_failure(failed: sarathi_provider::resilience::Failed) -> CallFailure {
    let retries = u32::try_from(failed.attempts.len().saturating_sub(1)).unwrap_or(u32::MAX);
    let e = failed.into_error();
    CallFailure {
        kind: kind_of(e.kind),
        detail: e.message.into(),
        status: e.status,
        request_id: None,
        retries,
    }
}

/// A Messages API answer body (as received, or as stored in the log) read as an answer.
///
/// # Errors
/// The body is not a Messages answer.
pub fn answer(body: &RawJson) -> Result<Received, CallFailure> {
    let r = parse(Bytes::copy_from_slice(body.as_str().as_bytes()))
        .map_err(|e| CallFailure::new(ErrorKind::Malformed, e.to_string()))?;
    Ok(Received::new(body.clone(), r.content, r.view))
}

/// The request `parts` describe, for the Messages API.
///
/// # Errors
/// The parts are of another protocol, or a stored value is not what its kind holds.
pub fn request(parts: &RequestParts<'_>) -> Result<MessagesRequest, String> {
    if parts.protocol != PROTOCOL {
        return Err(format!(
            "the session's protocol is {}, not {PROTOCOL}",
            parts.protocol
        ));
    }
    let present = |v: &RawJson| (v.as_str() != "null").then(|| v.clone());
    let (mut system, mut tools) = (present(parts.system), present(parts.tools));
    if read_params(parts.params)?.prompt_cache {
        // A system prompt with no block to mark (`""`, `[]`) leaves the marker to the last tool.
        if let Some(s) = system.as_ref().map(cache_marked).transpose()?.flatten() {
            system = Some(s);
        } else if let Some(t) = tools.as_ref().map(cache_marked).transpose()?.flatten() {
            tools = Some(t);
        }
    }
    let prefix = SessionPrefix::new(system, tools);
    let mut req = MessagesRequest::new(prefix, call_params(parts.params)?);
    // A run of tool results, and what joins it at the tool boundary: one user message.
    let mut group: Option<(Seq, Vec<String>)> = None;
    let flush = |req: &mut MessagesRequest, group: &mut Option<(Seq, Vec<String>)>| {
        if let Some((seq, blocks)) = group.take() {
            let content = RawJson::from_string(format!("[{}]", blocks.join(",")))
                .map_err(|e| e.to_string())?;
            req.push(MessageSlice::new(seq, Role::User, &content).map_err(|e| e.to_string())?);
        }
        Ok::<(), String>(())
    };
    for (seq, slice) in &parts.messages {
        match slice {
            Slice::ToolResult { block, .. } => {
                group
                    .get_or_insert_with(|| (*seq, Vec::new()))
                    .1
                    .push(block.as_str().to_owned());
            }
            Slice::User { content } => match &mut group {
                Some((_, blocks)) => blocks.extend(user_blocks(content)?),
                None => req
                    .push(MessageSlice::new(*seq, Role::User, content).map_err(|e| e.to_string())?),
            },
            Slice::Assistant { content, .. } => {
                flush(&mut req, &mut group)?;
                req.push(
                    MessageSlice::new(*seq, Role::Assistant, content).map_err(|e| e.to_string())?,
                );
            }
        }
    }
    flush(&mut req, &mut group)?;
    Ok(req)
}

/// `value` (a `system` string or a block or tool array) with a 5-minute cache breakpoint on its last block: a string
/// becomes one text block that carries it. A last block that already has a `cache_control` member (`null` included)
/// keeps its own. `None` when there is no block to mark: an empty string (the API refuses an empty text block that
/// carries a `cache_control`) or an empty array.
fn cache_marked(value: &RawJson) -> Result<Option<RawJson>, String> {
    let text = value.as_str();
    if text.starts_with('"') {
        if text == "\"\"" {
            return Ok(None);
        }
        let out = format!(r#"[{{"type":"text","text":{text},"cache_control":{EPHEMERAL}}}]"#);
        return RawJson::from_string(out)
            .map(Some)
            .map_err(|e| e.to_string());
    }
    let mut blocks: Vec<String> = serde_json::from_str::<Vec<&RawValue>>(text)
        .map_err(|e| format!("the session prefix cannot be marked for caching: {e}"))?
        .into_iter()
        .map(|b| b.get().to_owned())
        .collect();
    let Some(last) = blocks.last_mut() else {
        return Ok(None);
    };
    // A map, not an `Option` field: serde reads a `null` member as absent, and a second key would be added.
    let has_own = serde_json::from_str::<BTreeMap<String, &RawValue>>(last)
        .map_err(|e| format!("the session prefix cannot be marked for caching: {e}"))?
        .contains_key("cache_control");
    if !has_own {
        let open = last
            .trim_end()
            .strip_suffix('}')
            .ok_or("the last block of the session prefix is not an object")?
            .trim_end();
        let sep = if open.ends_with('{') { "" } else { "," };
        *last = format!(r#"{open}{sep}"cache_control":{EPHEMERAL}}}"#);
    }
    RawJson::from_string(format!("[{}]", blocks.join(",")))
        .map(Some)
        .map_err(|e| e.to_string())
}

/// A user message's content as blocks: a string becomes one text block, an array gives its blocks as they are.
fn user_blocks(content: &RawJson) -> Result<Vec<String>, String> {
    let text = content.as_str();
    if text.starts_with('"') {
        return Ok(vec![format!(r#"{{"type":"text","text":{text}}}"#)]);
    }
    let blocks: Vec<&RawValue> = serde_json::from_str(text).map_err(|e| e.to_string())?;
    Ok(blocks.into_iter().map(|b| b.get().to_owned()).collect())
}

/// The `tools` value for `tools`, or `None` for no tools.
///
/// # Errors
/// The rendered list is not JSON (a tool's schema is not valid JSON).
pub fn render_tools(tools: &[ToolDef]) -> Result<Option<RawJson>, CallFailure> {
    if tools.is_empty() {
        return Ok(None);
    }
    let items: Vec<String> = tools
        .iter()
        .map(|t| {
            format!(
                r#"{{"name":{},"description":{},"input_schema":{}}}"#,
                RawJson::string(&t.name).as_str(),
                RawJson::string(&t.description).as_str(),
                t.input_schema.as_str()
            )
        })
        .collect();
    RawJson::from_string(format!("[{}]", items.join(",")))
        .map(Some)
        .map_err(|e| invalid(format!("the tools cannot be rendered: {e}")))
}

/// A `tool_result` block.
pub fn result_block(call: &CallId, content: &RawJson, is_error: bool) -> RawJson {
    let error = if is_error { r#","is_error":true"# } else { "" };
    let text = format!(
        r#"{{"type":"tool_result","tool_use_id":{},"content":{}{error}}}"#,
        RawJson::string(call.as_str()).as_str(),
        content.as_str()
    );
    // Both parts are JSON values, so the block is one.
    crate::built_json(text)
}

/// The recipe's parameters: `{"model":…,"max_tokens":…,"extra":{…},"prompt_cache":true}`, `extra` as given,
/// `prompt_cache` only when on.
fn params_value(model: &str, max_tokens: u32, extra: Option<&RawJson>, cache: bool) -> RawJson {
    let extra = extra.map_or(String::new(), |e| format!(r#","extra":{}"#, e.as_str()));
    let cache = if cache { r#","prompt_cache":true"# } else { "" };
    let text = format!(
        r#"{{"model":{},"max_tokens":{max_tokens}{extra}{cache}}}"#,
        RawJson::string(model).as_str()
    );
    crate::built_json(text)
}

/// The recipe's parameters as stored: `extra` holds the request members besides `model` and `max_tokens`; a
/// compaction call's `compaction` member ([`sarathi_context::compaction_request`] adds it at the top) is sent after
/// them, and the prompt cache's top-level `cache_control` last. Any other member is refused, so nothing a recipe
/// holds is left out of the request without a word.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Params<'a> {
    model: String,
    max_tokens: u32,
    #[serde(borrow)]
    extra: Option<&'a RawValue>,
    #[serde(borrow)]
    compaction: Option<&'a RawValue>,
    #[serde(default)]
    prompt_cache: bool,
}

fn read_params(params: &RawJson) -> Result<Params<'_>, String> {
    serde_json::from_str(params.as_str())
        .map_err(|e| format!("the call parameters cannot be read: {e}"))
}

fn call_params(params: &RawJson) -> Result<CallParams, String> {
    let p = read_params(params)?;
    let base = CallParams::new(p.model, p.max_tokens);
    let mut members: Vec<String> = Vec::new();
    if let Some(e) = p.extra {
        let inner = e
            .get()
            .trim()
            .strip_prefix('{')
            .and_then(|t| t.strip_suffix('}'))
            .ok_or("`extra` is not an object")?
            .trim();
        if !inner.is_empty() {
            members.push(inner.to_owned());
        }
    }
    if let Some(c) = p.compaction {
        members.push(format!(r#""compaction":{}"#, c.get()));
    }
    if p.prompt_cache {
        members.push(format!(r#""cache_control":{EPHEMERAL}"#));
    }
    if members.is_empty() {
        return Ok(base);
    }
    // A member named twice (a cache member in the extras too) is refused by `with_extra`.
    let extra =
        RawJson::from_text(&format!("{{{}}}", members.join(","))).map_err(|e| e.to_string())?;
    base.with_extra(&extra).map_err(|e| e.to_string())
}

/// The request asks for a server compaction or sends a compaction block back: it needs [`COMPACTION_BETA`].
fn needs_compaction_beta(parts: &RequestParts<'_>) -> bool {
    #[derive(serde::Deserialize)]
    struct Extra<'a> {
        #[serde(borrow)]
        compaction: Option<&'a RawValue>,
    }
    #[derive(serde::Deserialize)]
    struct Block<'a> {
        #[serde(rename = "type", borrow)]
        kind: Option<std::borrow::Cow<'a, str>>,
    }
    let asks = read_params(parts.params).is_ok_and(|p| {
        p.compaction.is_some()
            || p.extra.is_some_and(|e| {
                serde_json::from_str::<Extra<'_>>(e.get()).is_ok_and(|x| x.compaction.is_some())
            })
    });
    asks || parts.messages.iter().any(|(_, slice)| match slice {
        Slice::Assistant { content, .. } => {
            serde_json::from_str::<Vec<Block<'_>>>(content.as_str())
                .is_ok_and(|bs| bs.iter().any(|b| b.kind.as_deref() == Some("compaction")))
        }
        _ => false,
    })
}

fn received(r: MessagesResponse) -> Result<Received, CallFailure> {
    let body = RawJson::from_slice(&r.raw)
        .map_err(|e| CallFailure::new(ErrorKind::Malformed, e.to_string()))?;
    let mut out = Received::new(body, r.content, r.view);
    out.sse = r.sse.map(|b| String::from_utf8_lossy(&b).into_owned());
    out.request_id = r.request_id.map(Into::into);
    Ok(out)
}

fn kind_of(kind: sarathi_provider::ErrorKind) -> ErrorKind {
    serde_json::from_value(serde_json::Value::String(kind.as_str().to_owned()))
        .unwrap_or(ErrorKind::Unknown)
}

fn invalid(detail: impl Into<Box<str>>) -> CallFailure {
    CallFailure::new(ErrorKind::InvalidRequest, detail)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(s: &str) -> RawJson {
        RawJson::from_text(s).unwrap()
    }

    fn parts<'a>(
        params: &'a RawJson,
        system: &'a RawJson,
        messages: Vec<(Seq, Slice<'a>)>,
    ) -> RequestParts<'a> {
        RequestParts {
            protocol: PROTOCOL,
            system,
            tools: system,
            messages,
            params,
        }
    }

    fn body(params: &RawJson) -> String {
        let user = raw(r#""hi""#);
        let null = RawJson::null();
        let p = parts(
            params,
            &null,
            vec![(Seq(2), Slice::User { content: &user })],
        );
        String::from_utf8(request(&p).unwrap().body(Endpoint::Messages)).unwrap()
    }

    #[test]
    fn a_compaction_member_is_sent_after_the_extras() {
        let b = body(&raw(
            r#"{"model":"m","max_tokens":9,"extra":{"thinking":{"type":"enabled"}},"compaction":{"type":"summarize"}}"#,
        ));
        assert!(
            b.contains(r#""thinking":{"type":"enabled"},"compaction":{"type":"summarize"}"#),
            "{b}"
        );
        let b = body(&raw(
            r#"{"model":"m","max_tokens":9,"compaction":{"type":"summarize"}}"#,
        ));
        assert!(b.contains(r#""compaction":{"type":"summarize"}"#), "{b}");
        let b = body(&raw(
            r#"{"model":"m","max_tokens":9,"extra":{ },"compaction":{"type":"summarize"}}"#,
        ));
        assert!(b.contains(r#""compaction":{"type":"summarize"}"#), "{b}");
    }

    #[test]
    fn a_member_the_recipe_cannot_send_is_refused() {
        let p = raw(r#"{"model":"m","max_tokens":9,"temperature":0.5}"#);
        assert!(call_params(&p).is_err());
        let p = raw(
            r#"{"model":"m","max_tokens":9,"extra":{"compaction":{}},"compaction":{"type":"summarize"}}"#,
        );
        assert!(call_params(&p).is_err(), "two compaction members");
    }

    #[test]
    fn the_beta_goes_with_a_compaction_call_or_a_block_sent_back() {
        let null = RawJson::null();
        let plain = raw(r#"{"model":"m","max_tokens":9}"#);
        let asks = raw(r#"{"model":"m","max_tokens":9,"compaction":{"type":"summarize"}}"#);
        let user = raw(r#""hi""#);
        let text = raw(r#"[{"type":"text","text":"ok"}]"#);
        let block = raw(r#"[{"type":"compaction","content":"c","signature":"s"}]"#);
        let assistant = |content: &RawJson| Slice::Assistant {
            content: content.clone(),
            calls: &[],
        };
        assert!(!needs_compaction_beta(&parts(
            &plain,
            &null,
            vec![
                (Seq(2), Slice::User { content: &user }),
                (Seq(3), assistant(&text))
            ]
        )));
        assert!(needs_compaction_beta(&parts(&asks, &null, vec![])));
        assert!(needs_compaction_beta(&parts(
            &plain,
            &null,
            vec![
                (Seq(2), assistant(&block)),
                (Seq(3), Slice::User { content: &user })
            ]
        )));
    }

    fn cached_body(system: &RawJson, tools: &RawJson, extra: &str) -> Result<String, String> {
        let params = raw(&format!(
            r#"{{"model":"m","max_tokens":9{extra},"prompt_cache":true}}"#
        ));
        let user = raw(r#""hi""#);
        let p = RequestParts {
            protocol: PROTOCOL,
            system,
            tools,
            messages: vec![(Seq(2), Slice::User { content: &user })],
            params: &params,
        };
        request(&p).map(|r| String::from_utf8(r.body(Endpoint::Messages)).unwrap())
    }

    #[test]
    fn a_cached_call_marks_the_system_and_asks_for_automatic_caching() {
        let tools = raw(r#"[{"name":"edit","input_schema":{"type":"object"}}]"#);
        let b = cached_body(&raw(r#""be brief""#), &tools, "").unwrap();
        assert!(
            b.contains(
                r#""system":[{"type":"text","text":"be brief","cache_control":{"type":"ephemeral"}}],"tools":[{"name":"edit","input_schema":{"type":"object"}}],"#
            ),
            "{b}"
        );
        assert!(
            b.ends_with(r#"],"cache_control":{"type":"ephemeral"}}"#),
            "{b}"
        );
        // The same parts give the same bytes.
        assert_eq!(b, cached_body(&raw(r#""be brief""#), &tools, "").unwrap());
    }

    #[test]
    fn the_marker_goes_on_the_last_system_block_or_else_the_last_tool() {
        let null = RawJson::null();
        let blocks = raw(r#"[{"type":"text","text":"a"}, {"type":"text","text":"b"}]"#);
        let b = cached_body(&blocks, &null, "").unwrap();
        assert!(
            b.contains(
                r#""system":[{"type":"text","text":"a"},{"type":"text","text":"b","cache_control":{"type":"ephemeral"}}]"#
            ),
            "{b}"
        );
        let marked =
            raw(r#"[{"type":"text","text":"a","cache_control":{"type":"ephemeral","ttl":"1h"}}]"#);
        let b = cached_body(&marked, &null, "").unwrap();
        assert!(b.contains(r#""system":[{"type":"text","text":"a","cache_control":{"type":"ephemeral","ttl":"1h"}}]"#), "{b}");
        let tools = raw(r#"[{"name":"a","input_schema":{}},{"name":"b","input_schema":{}}]"#);
        let b = cached_body(&null, &tools, "").unwrap();
        assert!(
            b.contains(
                r#""tools":[{"name":"a","input_schema":{}},{"name":"b","input_schema":{},"cache_control":{"type":"ephemeral"}}]"#
            ),
            "{b}"
        );
        assert!(!b.contains(r#""system""#), "{b}");
    }

    #[test]
    fn an_uncached_call_is_unchanged_and_a_second_cache_member_is_refused() {
        let b = body(&raw(r#"{"model":"m","max_tokens":9}"#));
        assert!(!b.contains("cache_control"), "{b}");
        let null = RawJson::null();
        let e = cached_body(
            &null,
            &null,
            r#","extra":{"cache_control":{"type":"ephemeral"}}"#,
        );
        assert!(e.is_err(), "{e:?}");
        // Extras and a compaction member go before the cache member.
        let b = cached_body(
            &null,
            &null,
            r#","extra":{"thinking":{"type":"adaptive"}},"compaction":{"type":"summarize"}"#,
        )
        .unwrap();
        assert!(
            b.ends_with(r#""thinking":{"type":"adaptive"},"compaction":{"type":"summarize"},"cache_control":{"type":"ephemeral"}}"#),
            "{b}"
        );
    }

    /// A caller over a one-slot chain; nothing is sent, so the address is never dialled.
    fn caller() -> AnthropicCaller {
        let target = sarathi_provider::Target::anthropic("k").with_base_url("http://127.0.0.1:9");
        let client = sarathi_provider::Client::new(target).unwrap();
        let chain = Chain::new(vec![sarathi_provider::Slot::new("main", client, "m")]).unwrap();
        AnthropicCaller::new(chain, 9).unwrap()
    }

    #[test]
    fn the_cache_setting_survives_new_extras_in_either_order() {
        let extra = raw(r#"{"thinking":{"type":"adaptive"}}"#);
        let cached = r#"{"model":"m","max_tokens":9,"extra":{"thinking":{"type":"adaptive"}},"prompt_cache":true}"#;
        let a = caller()
            .with_prompt_cache()
            .unwrap()
            .with_extra(&extra)
            .unwrap();
        assert_eq!(a.params().as_str(), cached);
        let b = caller()
            .with_extra(&extra)
            .unwrap()
            .with_prompt_cache()
            .unwrap();
        assert_eq!(b.params().as_str(), cached);
        // Twice is the same as once.
        let c = b.with_prompt_cache().unwrap();
        assert_eq!(c.params().as_str(), cached);
        assert_eq!(
            caller().params().as_str(),
            r#"{"model":"m","max_tokens":9}"#
        );
        // An extra `cache_control` beside the cache is refused, whichever comes first.
        let own = raw(r#"{"cache_control":{"type":"ephemeral"}}"#);
        assert!(
            caller()
                .with_extra(&own)
                .unwrap()
                .with_prompt_cache()
                .is_err()
        );
        assert!(
            caller()
                .with_prompt_cache()
                .unwrap()
                .with_extra(&own)
                .is_err()
        );
    }

    #[test]
    fn a_prefix_with_nothing_to_mark_leaves_the_marker_to_the_tools() {
        let tools = raw(r#"[{"name":"a","input_schema":{}}]"#);
        let marked_tools =
            r#""tools":[{"name":"a","input_schema":{},"cache_control":{"type":"ephemeral"}}]"#;
        for system in [r#""""#, "[]"] {
            let b = cached_body(&raw(system), &tools, "").unwrap();
            assert!(b.contains(marked_tools), "{system}: {b}");
            assert!(
                b.contains(&format!(r#""system":{system},"#)),
                "{system}: {b}"
            );
        }
        // A `null` cache_control on the last block is its own: no second key.
        let own = raw(r#"[{"type":"text","text":"a","cache_control":null}]"#);
        let b = cached_body(&own, &RawJson::null(), "").unwrap();
        assert!(
            b.contains(r#""system":[{"type":"text","text":"a","cache_control":null}]"#),
            "{b}"
        );
    }
}
