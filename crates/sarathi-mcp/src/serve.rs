// SPDX-License-Identifier: Apache-2.0
//! The server side: a host's own tools, offered to outside agents.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt};
use sarathi_protocol::CallId;
use sarathi_tools::{CallContext, ToolRunner, ToolSpec, Toolbox};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{Mutex, Semaphore};

use crate::tool::{MAX_RESULT_BYTES, cap};

/// How long a writing call that was told to stop may take to return.
const WRITE_GRACE: Duration = Duration::from_secs(30);

/// What is served and within which limits.
#[derive(Debug, Clone)]
pub struct ServeOptions {
    /// The server's name, as clients see it.
    pub name: String,
    /// The server's version.
    pub version: String,
    /// The writing tools to serve, by name. A tool that is not read-only and not named here is
    /// neither listed nor callable. Naming it does not allow it: the gate still decides.
    pub writing_tools: Vec<String>,
    /// Limit for one call, the wait for its turn and a permission question included. A writing call
    /// that runs out of time, or that the client cancels, is signalled to stop and given 30 seconds
    /// to return; a read-only one is dropped.
    pub call_timeout: Duration,
    /// Calls that may wait while one runs; the next is refused.
    pub max_waiting: usize,
}

impl ServeOptions {
    /// Read-only tools only; 10 minutes for a call, 4 calls waiting.
    pub fn new(name: impl Into<String>, version: impl Into<String>) -> Self {
        ServeOptions {
            name: name.into(),
            version: version.into(),
            writing_tools: Vec::new(),
            call_timeout: Duration::from_secs(600),
            max_waiting: 4,
        }
    }
}

/// Why tools could not be served.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ServeError {
    /// [`ServeOptions::writing_tools`] names a tool the runner does not have.
    #[error("no tool is named `{0}`")]
    UnknownTool(Box<str>),
    /// A tool's name is not one a client accepts.
    #[error("the tool name `{0}` is not 1 to 64 of a-z, A-Z, 0-9, `_`, `-`, `.`")]
    Name(Box<str>),
    /// A tool's input schema is not a JSON object.
    #[error("the input schema of `{0}` is not a JSON object")]
    Schema(Box<str>),
    /// The session with the client could not be started or ended abnormally.
    #[error("the MCP session failed: {0}")]
    Session(String),
}

/// A [`ToolRunner`] served over MCP. Calls run one at a time, each through the runner's hooks and
/// permission gate. The list of served tools is fixed when the service is made.
pub struct McpService<T: Toolbox> {
    runner: Mutex<ToolRunner<T>>,
    served: Vec<rmcp::model::Tool>,
    info: Implementation,
    timeout: Duration,
    /// One permit for the running call and one for each that may wait.
    places: Semaphore,
    calls: AtomicU64,
}

impl<T: Toolbox + 'static> McpService<T> {
    /// Serves the read-only tools of `runner` and the writing tools `options` names.
    ///
    /// # Errors
    /// [`ServeError`] when an opt-in names no tool, or a tool to serve cannot be listed.
    pub fn new(runner: ToolRunner<T>, options: ServeOptions) -> Result<Self, ServeError> {
        let specs = runner.specs();
        if let Some(name) = options
            .writing_tools
            .iter()
            .find(|name| !specs.iter().any(|s| &s.name == *name))
        {
            return Err(ServeError::UnknownTool(name.as_str().into()));
        }
        let mut served = specs
            .iter()
            .filter(|s| s.read_only || options.writing_tools.contains(&s.name))
            .map(listing)
            .collect::<Result<Vec<_>, _>>()?;
        served.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(McpService {
            runner: Mutex::new(runner),
            served,
            info: Implementation::new(options.name, options.version),
            timeout: options.call_timeout,
            places: Semaphore::new(
                options
                    .max_waiting
                    .saturating_add(1)
                    .min(Semaphore::MAX_PERMITS),
            ),
            calls: AtomicU64::new(0),
        })
    }

    /// Serves one client until it closes the connection.
    ///
    /// # Errors
    /// [`ServeError::Session`] when the client does not speak MCP or the session breaks.
    pub async fn serve<R, W>(self, read: R, write: W) -> Result<(), ServeError>
    where
        R: AsyncRead + Send + Unpin + 'static,
        W: AsyncWrite + Send + Unpin + 'static,
    {
        let session = |e: &dyn std::fmt::Display| ServeError::Session(e.to_string());
        let running = ServiceExt::serve(self, (read, write))
            .await
            .map_err(|e| session(&e))?;
        running.waiting().await.map_err(|e| session(&e))?;
        Ok(())
    }

    /// Serves the client on this process's standard input and output. Nothing else may write to
    /// standard output while this runs.
    ///
    /// # Errors
    /// As [`McpService::serve`].
    pub async fn serve_stdio(self) -> Result<(), ServeError> {
        let (read, write) = rmcp::transport::stdio();
        self.serve(read, write).await
    }

    async fn run(
        &self,
        name: &str,
        input: Value,
        cancelled: impl Future<Output = ()> + Send,
    ) -> Result<String, String> {
        let Some(tool) = self.served.iter().find(|t| t.name == name) else {
            return Err(cap(format!("unknown tool `{name}`"), MAX_RESULT_BYTES));
        };
        let writes = tool
            .annotations
            .as_ref()
            .is_none_or(|a| a.read_only_hint != Some(true));
        let _place = self
            .places
            .try_acquire()
            .map_err(|_| "the server is busy; try again later".to_owned())?;
        let cx = CallContext::new(CallId::from(
            format!("mcp-{}", self.calls.fetch_add(1, Ordering::Relaxed)).as_str(),
        ));
        let started = AtomicBool::new(false);
        let mut work = std::pin::pin!(async {
            let mut runner = self.runner.lock().await;
            started.store(true, Ordering::Relaxed);
            runner.run(&cx, name, input).await
        });
        let done = tokio::select! {
            () = cancelled => Err("cancelled"),
            done = tokio::time::timeout(self.timeout, &mut work) => done.map_err(|_| {
                if started.load(Ordering::Relaxed) {
                    "the call did not finish in time; its effect is unknown"
                } else {
                    "the call did not run: the server was busy for the whole time limit"
                }
            }),
        };
        let done = match done {
            Ok(done) => done,
            Err(why) => {
                cx.stop.fire();
                if writes && started.load(Ordering::Relaxed) {
                    // The answer stays `why`; this only lets the tool finish cleanly.
                    let _late = tokio::time::timeout(WRITE_GRACE, &mut work).await;
                }
                return Err(why.to_owned());
            }
        };
        let text = cap(done.text, MAX_RESULT_BYTES);
        if done.is_error { Err(text) } else { Ok(text) }
    }
}

/// A tool as `tools/list` shows it.
fn listing(spec: &ToolSpec) -> Result<rmcp::model::Tool, ServeError> {
    let name = spec.name.as_str();
    let chars_ok = name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    if name.is_empty() || name.len() > 64 || !chars_ok {
        return Err(ServeError::Name(name.into()));
    }
    let Value::Object(schema) = &spec.input_schema else {
        return Err(ServeError::Schema(name.into()));
    };
    let mut tool = rmcp::model::Tool::new(
        spec.name.clone(),
        spec.description.clone(),
        Arc::new(schema.clone()),
    );
    tool.annotations = Some(ToolAnnotations::new().read_only(spec.read_only));
    Ok(tool)
}

impl<T: Toolbox + 'static> ServerHandler for McpService<T> {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(self.info.clone())
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(self.served.clone()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let input = Value::Object(request.arguments.unwrap_or_default());
        let outcome = self.run(&request.name, input, context.ct.cancelled()).await;
        Ok(match outcome {
            Ok(text) => CallToolResult::success(vec![ContentBlock::text(text)]),
            Err(text) => CallToolResult::error(vec![ContentBlock::text(text)]),
        }
        .into())
    }
}

#[cfg(test)]
mod tests {
    use sarathi_tools::{Effect, Gate, Hooks, Policy, Rule, Scope, Tool, ToolSet};

    use super::*;

    struct Read;
    impl Tool for Read {
        fn spec(&self) -> ToolSpec {
            ToolSpec::new("read", "d", serde_json::json!({"type": "object"})).read_only()
        }
        fn call<'a>(
            &'a self,
            _: &'a Value,
            _: &'a CallContext,
        ) -> sarathi_tools::BoxFuture<'a, Result<String, String>> {
            Box::pin(std::future::ready(Ok(String::new())))
        }
    }

    #[tokio::test]
    async fn a_call_that_never_got_the_runner_says_it_did_not_run() {
        let mut set = ToolSet::new();
        assert!(set.add(Read).is_ok());
        let runner = ToolRunner::new(set, Gate::new(Policy::default(), None), Hooks::new());
        let mut options = ServeOptions::new("s", "1");
        options.call_timeout = Duration::from_millis(10);
        let Ok(service) = McpService::new(runner, options) else {
            unreachable!("the tool can be listed")
        };
        let held = service.runner.lock().await;
        let outcome = service
            .run("read", Value::Null, std::future::pending())
            .await;
        drop(held);
        assert_eq!(
            outcome,
            Err("the call did not run: the server was busy for the whole time limit".to_owned())
        );
    }

    /// Writes until it is told to stop, then says that it saw the signal.
    struct Write(Arc<AtomicBool>);
    impl Tool for Write {
        fn spec(&self) -> ToolSpec {
            ToolSpec::new("write", "d", serde_json::json!({"type": "object"}))
        }
        fn call<'a>(
            &'a self,
            _: &'a Value,
            cx: &'a CallContext,
        ) -> sarathi_tools::BoxFuture<'a, Result<String, String>> {
            Box::pin(async move {
                cx.stop.stopped().await;
                self.0.store(true, Ordering::SeqCst);
                Ok("stopped".to_owned())
            })
        }
    }

    #[tokio::test]
    async fn a_writing_call_out_of_time_is_told_to_stop_and_may_return() {
        let seen = Arc::new(AtomicBool::new(false));
        let mut set = ToolSet::new();
        assert!(set.add(Write(Arc::clone(&seen))).is_ok());
        let mut policy = Policy::default();
        let Ok(rule) = Rule::parse(Effect::Allow, "write") else {
            unreachable!("a tool name is a rule")
        };
        policy.add(Scope::Project, rule);
        let runner = ToolRunner::new(set, Gate::new(policy, None), Hooks::new());
        let mut options = ServeOptions::new("s", "1");
        options.writing_tools = vec!["write".to_owned()];
        options.call_timeout = Duration::from_millis(10);
        let Ok(service) = McpService::new(runner, options) else {
            unreachable!("the tool can be listed")
        };
        let outcome = service
            .run("write", serde_json::json!({}), std::future::pending())
            .await;
        assert_eq!(
            outcome,
            Err("the call did not finish in time; its effect is unknown".to_owned())
        );
        assert!(seen.load(Ordering::SeqCst));
    }
}
