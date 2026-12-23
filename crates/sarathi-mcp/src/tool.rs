// SPDX-License-Identifier: Apache-2.0
//! One server tool as a [`Tool`].

use std::sync::Arc;
use std::time::Duration;

use rmcp::RoleClient;
use rmcp::model::{CallToolRequestParams, CallToolResult, ContentBlock};
use rmcp::service::RunningService;
use sarathi_tools::{BoxFuture, CallContext, Tool, ToolSpec};
use serde_json::Value;

use crate::server::{Hide, ServerOptions, shown};

/// Tools taken from one server.
const MAX_TOOLS: usize = 256;
/// Bytes of a description that reach the model.
const MAX_DESCRIPTION_BYTES: usize = 2048;
/// Bytes of an input schema; a larger one drops the tool.
const MAX_SCHEMA_BYTES: usize = 32 * 1024;
/// Bytes of one result that reach the model.
pub(crate) const MAX_RESULT_BYTES: usize = 64 * 1024;
/// Skipped tools that are named; the rest are only counted.
const MAX_SKIPPED: usize = 32;
/// Longest tool name model APIs accept.
const MAX_NAME_BYTES: usize = 64;

/// A tool the server listed that is not offered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    /// The server's name for it.
    pub name: String,
    /// Why.
    pub reason: &'static str,
}

/// A server tool, offered as `mcp__<server>__<tool>`. A stopped or timed-out call asks the server to cancel;
/// whether the server did the work is then unknown.
#[derive(Clone)]
pub struct McpTool {
    client: Arc<RunningService<RoleClient, ()>>,
    server: String,
    remote: String,
    spec: ToolSpec,
    timeout: Duration,
    hide: Option<Arc<Hide>>,
}

impl Tool for McpTool {
    fn spec(&self) -> ToolSpec {
        self.spec.clone()
    }

    fn call<'a>(
        &'a self,
        input: &'a Value,
        cx: &'a CallContext,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            let mut params = CallToolRequestParams::new(self.remote.clone());
            match input {
                Value::Object(map) => params = params.with_arguments(map.clone()),
                Value::Null => {}
                _ => return Err("the input must be a JSON object".to_owned()),
            }
            if cx.stop.is_stopped() {
                return Err("stopped: the call was not sent".to_owned());
            }
            // Dropping the request future tells the server it is cancelled, on a stop or a timeout.
            let request = tokio::time::timeout(self.timeout, self.client.peer().call_tool(params));
            let result = tokio::select! {
                biased;
                () = cx.stop.stopped() => {
                    return Err(format!(
                        "stopped: MCP server `{}` was asked to cancel the call; its effect is unknown",
                        self.server
                    ));
                }
                result = request => result,
            };
            let result = result
                .map_err(|_| format!("MCP server `{}` did not answer in time", self.server))?
                .map_err(|e| {
                    cap(
                        format!(
                            "MCP server `{}`: {}",
                            self.server,
                            shown(self.hide.as_deref(), &e)
                        ),
                        MAX_RESULT_BYTES,
                    )
                })?;
            observe(result)
        })
    }
}

/// The text of a result; `Err` when the server marked it as a tool error.
fn observe(result: CallToolResult) -> Result<String, String> {
    let mut parts: Vec<String> = result
        .content
        .into_iter()
        .map(|block| match block {
            ContentBlock::Text(text) => text.text,
            ContentBlock::Image(_) => "[image omitted]".to_owned(),
            ContentBlock::Audio(_) => "[audio omitted]".to_owned(),
            ContentBlock::Resource(_) => "[embedded resource omitted]".to_owned(),
            ContentBlock::ResourceLink(link) => format!("[resource: {}]", link.uri),
            _ => "[unsupported content omitted]".to_owned(),
        })
        .collect();
    if parts.is_empty() {
        parts.extend(result.structured_content.map(|v| v.to_string()));
    }
    let text = cap(parts.join("\n"), MAX_RESULT_BYTES);
    if result.is_error == Some(true) {
        Err(text)
    } else {
        Ok(text)
    }
}

/// Cuts `text` at a character boundary and says that it did.
pub(crate) fn cap(mut text: String, max: usize) -> String {
    if text.len() > max {
        let mut end = max;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push_str("\n[cut: too long]");
    }
    text
}

/// The name the model sees, if the server's name can be used as it is. Names are not rewritten:
/// two tools could then answer to one name.
fn full_name(server: &str, remote: &str) -> Option<String> {
    let chars_ok = !remote.is_empty()
        && remote
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    let name = format!("mcp__{server}__{remote}");
    (chars_ok && name.len() <= MAX_NAME_BYTES).then_some(name)
}

/// The offered tools, sorted so that the prompt prefix does not depend on the server's order.
pub(crate) fn build_tools(
    options: &ServerOptions,
    client: &Arc<RunningService<RoleClient, ()>>,
    mut listed: Vec<rmcp::model::Tool>,
    hide: Option<&Arc<Hide>>,
) -> (Vec<McpTool>, Vec<Skipped>, usize) {
    listed.sort_by(|a, b| a.name.cmp(&b.name));
    let mut tools: Vec<McpTool> = Vec::new();
    let mut skipped = Vec::new();
    let mut unlisted = 0;
    for tool in listed {
        let remote = tool.name.into_owned();
        let mut skip = |reason| {
            if skipped.len() == MAX_SKIPPED {
                unlisted += 1;
                return;
            }
            skipped.push(Skipped {
                name: cap(remote.clone(), MAX_NAME_BYTES),
                reason,
            });
        };
        let Some(name) = full_name(&options.name, &remote) else {
            skip("the name is too long or has a character other than a-z, A-Z, 0-9, `_`, `-`");
            continue;
        };
        if tools.last().is_some_and(|t| t.remote == remote) {
            skip("listed twice");
            continue;
        }
        if tools.len() == MAX_TOOLS {
            skip("the server lists too many tools");
            continue;
        }
        let schema = Value::Object((*tool.input_schema).clone());
        if schema.to_string().len() > MAX_SCHEMA_BYTES {
            skip("the input schema is too large");
            continue;
        }
        let description = cap(
            tool.description.map(Into::into).unwrap_or_default(),
            MAX_DESCRIPTION_BYTES,
        );
        let mut spec = ToolSpec::new(name, description, schema);
        if options.read_only.contains(&remote) {
            spec = spec.read_only();
        }
        tools.push(McpTool {
            client: Arc::clone(client),
            server: options.name.clone(),
            remote,
            spec,
            timeout: options.call_timeout,
            hide: hide.cloned(),
        });
    }
    (tools, skipped, unlisted)
}
