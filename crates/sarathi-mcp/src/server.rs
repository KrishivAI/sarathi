// SPDX-License-Identifier: Apache-2.0
//! Connecting to one server and listing its tools.

use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use rmcp::RoleClient;
use rmcp::model::ProtocolVersion;
use rmcp::service::{ClientLifecycleMode, ClientServiceExt, RunningService};
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::transport::{IntoTransport, StreamableHttpClientTransport, TokioChildProcess};
use sarathi_tools::{ToolError, ToolSet};

use crate::tool::{MAX_RESULT_BYTES, McpTool, Skipped, build_tools, cap};

/// The variables a child server inherits. Everything else, API keys included, must be given in
/// [`StdioCommand::env`].
const INHERITED_ENV: &[&str] = &[
    "PATH",
    "HOME",
    "LANG",
    "LC_ALL",
    "TMPDIR",
    "TEMP",
    "TMP",
    "SystemRoot",
    "USERPROFILE",
];

/// How to treat one server.
#[derive(Debug, Clone)]
pub struct ServerOptions {
    /// Prefix of its tool names: 1 to 32 of `a-z`, `0-9` and `-`.
    pub name: String,
    /// The server's tool names that the caller knows only read. The server's own `readOnlyHint`
    /// is not used: it would let a server skip the permission question.
    pub read_only: Vec<String>,
    /// Limit for connecting and listing.
    pub connect_timeout: Duration,
    /// Limit for one tool call.
    pub call_timeout: Duration,
}

impl ServerOptions {
    /// Every tool is a writing tool; 30 s to connect, 120 s for a call.
    pub fn new(name: impl Into<String>) -> Self {
        ServerOptions {
            name: name.into(),
            read_only: Vec::new(),
            connect_timeout: Duration::from_secs(30),
            call_timeout: Duration::from_secs(120),
        }
    }
}

/// A server run as a child process, spoken to on its standard input and output.
#[derive(Clone, Default)]
pub struct StdioCommand {
    /// The program.
    pub program: PathBuf,
    /// Its arguments.
    pub args: Vec<OsString>,
    /// Variables to set beyond the inherited few.
    pub env: Vec<(OsString, OsString)>,
    /// Working directory; the caller's when `None`.
    pub cwd: Option<PathBuf>,
}

/// Variables are shown by name only; their values are often keys.
impl fmt::Debug for StdioCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let env: Vec<&OsString> = self.env.iter().map(|(name, _)| name).collect();
        f.debug_struct("StdioCommand")
            .field("program", &self.program)
            .field("args", &self.args)
            .field("env", &env)
            .field("cwd", &self.cwd)
            .finish()
    }
}

/// Why a server could not be used.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum McpError {
    /// The configured server name is not usable as a tool-name prefix.
    #[error("server name `{0}` must be 1 to 32 of a-z, 0-9 and `-`")]
    BadName(String),
    /// Plain HTTP to another machine would send the token and the data in the clear.
    #[error("`{0}` must be https, or http to this machine")]
    InsecureUrl(
        /// Scheme, host and port only: the rest of a URL can hold credentials.
        String,
    ),
    /// The child process did not start.
    #[error("cannot start the server: {0}")]
    Spawn(#[source] std::io::Error),
    /// The handshake or the tool listing failed.
    #[error("server `{server}`: {reason}")]
    Server {
        /// The configured name.
        server: String,
        /// What the client library reported.
        reason: String,
    },
    /// The server did not answer in time.
    #[error("server `{0}` did not answer in time")]
    Timeout(String),
}

/// A connected server. Its tools keep the connection alive.
pub struct McpServer {
    tools: Vec<McpTool>,
    skipped: Vec<Skipped>,
    unlisted_skips: usize,
}

impl McpServer {
    /// Starts `command` and connects to it. Its standard error is discarded.
    ///
    /// # Errors
    /// [`McpError`] when the program does not start or does not speak MCP.
    pub async fn stdio(options: ServerOptions, command: StdioCommand) -> Result<Self, McpError> {
        check_name(&options.name)?;
        let mut cmd = tokio::process::Command::new(&command.program);
        cmd.args(&command.args).env_clear();
        for key in INHERITED_ENV {
            if let Some(value) = std::env::var_os(key) {
                cmd.env(key, value);
            }
        }
        cmd.envs(command.env.iter().map(|(k, v)| (k, v)));
        if let Some(cwd) = &command.cwd {
            cmd.current_dir(cwd);
        }
        let (transport, _) = TokioChildProcess::builder(cmd)
            .stderr(Stdio::null())
            .spawn()
            .map_err(McpError::Spawn)?;
        Self::connect(options, transport).await
    }

    /// Connects over streamable HTTP, sending `token` as a bearer token. Redirects are not
    /// followed. An `http` address is reached directly, never through a proxy from the
    /// environment.
    ///
    /// # Errors
    /// [`McpError`] for a plain-HTTP address of another machine, or a failed connection.
    pub async fn http(
        options: ServerOptions,
        url: &str,
        token: Option<&str>,
    ) -> Result<Self, McpError> {
        check_name(&options.name)?;
        let parsed = check_url(url)?;
        let mut builder = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none());
        if parsed.scheme() == "http" {
            // A proxy would get the token and the data in the clear.
            builder = builder.no_proxy();
        }
        let client = builder
            .build()
            .map_err(|e| server_error(&options.name, &e))?;
        let mut config = StreamableHttpClientTransportConfig::with_uri(url);
        if let Some(token) = token {
            config = config.auth_header(token);
        }
        let transport = StreamableHttpClientTransport::with_client(client, config);
        let hide = Some(Arc::new(Hide::new(&parsed)));
        Self::open(options, transport, hide).await
    }

    /// Connects over any transport of the client library.
    ///
    /// # Errors
    /// [`McpError`] when the handshake or the listing fails or times out.
    pub async fn connect<T, E, A>(options: ServerOptions, transport: T) -> Result<Self, McpError>
    where
        T: IntoTransport<RoleClient, E, A>,
        E: std::error::Error + Send + Sync + 'static,
    {
        Self::open(options, transport, None).await
    }

    /// `hide` is taken out of the client library's error texts.
    async fn open<T, E, A>(
        options: ServerOptions,
        transport: T,
        hide: Option<Arc<Hide>>,
    ) -> Result<Self, McpError>
    where
        T: IntoTransport<RoleClient, E, A>,
        E: std::error::Error + Send + Sync + 'static,
    {
        check_name(&options.name)?;
        let lifecycle = ClientLifecycleMode::Auto {
            preferred_versions: vec![ProtocolVersion::LATEST],
            legacy_version: Some(ProtocolVersion::LATEST_WITH_INITIALIZE),
        };
        let listing = async {
            let client: RunningService<RoleClient, ()> = ()
                .serve_with_lifecycle(transport, lifecycle)
                .await
                .map_err(|e| server_error(&options.name, &shown(hide.as_deref(), &e)))?;
            let listed = client
                .peer()
                .list_all_tools()
                .await
                .map_err(|e| server_error(&options.name, &shown(hide.as_deref(), &e)))?;
            Ok::<_, McpError>((client, listed))
        };
        let (client, listed) = tokio::time::timeout(options.connect_timeout, listing)
            .await
            .map_err(|_| McpError::Timeout(options.name.clone()))??;
        let (tools, skipped, unlisted_skips) =
            build_tools(&options, &Arc::new(client), listed, hide.as_ref());
        Ok(McpServer {
            tools,
            skipped,
            unlisted_skips,
        })
    }

    /// The usable tools, sorted by name.
    pub fn tools(&self) -> &[McpTool] {
        &self.tools
    }

    /// Tools the server listed that are not offered, and why; the first 32 of them.
    pub fn skipped(&self) -> &[Skipped] {
        &self.skipped
    }

    /// How many more tools were skipped than [`McpServer::skipped`] names.
    pub fn unlisted_skips(&self) -> usize {
        self.unlisted_skips
    }

    /// Adds every tool to `set`.
    ///
    /// # Errors
    /// [`ToolError`] when a name is already taken.
    pub fn add_to(&self, set: &mut ToolSet) -> Result<(), ToolError> {
        for tool in &self.tools {
            set.add(tool.clone())?;
        }
        Ok(())
    }
}

fn server_error(server: &str, error: &dyn std::fmt::Display) -> McpError {
    McpError::Server {
        server: server.to_owned(),
        reason: cap(error.to_string(), MAX_RESULT_BYTES),
    }
}

/// A server's URL as the HTTP library prints it, and what to show instead: the path and the
/// query can hold a key, and errors reach logs and the model.
pub(crate) struct Hide {
    url: String,
    origin: String,
}

impl Hide {
    fn new(url: &reqwest::Url) -> Self {
        let mut printed = url.clone();
        // The library sends these as a header and leaves them out of the URL.
        let _ = printed.set_username("");
        let _ = printed.set_password(None);
        Hide {
            url: printed.into(),
            origin: origin(url),
        }
    }
}

/// The text of a client library error.
pub(crate) fn shown(hide: Option<&Hide>, error: &dyn std::fmt::Display) -> String {
    let text = error.to_string();
    match hide {
        Some(hide) => text.replace(&hide.url, &hide.origin),
        None => text,
    }
}

fn check_name(name: &str) -> Result<(), McpError> {
    let ok = (1..=32).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    ok.then_some(())
        .ok_or_else(|| McpError::BadName(name.to_owned()))
}

fn check_url(url: &str) -> Result<reqwest::Url, McpError> {
    let parsed =
        reqwest::Url::parse(url).map_err(|_| McpError::InsecureUrl("<not a URL>".to_owned()))?;
    let local = matches!(parsed.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    match parsed.scheme() {
        "https" => Ok(parsed),
        "http" if local => Ok(parsed),
        _ => Err(McpError::InsecureUrl(origin(&parsed))),
    }
}

/// `scheme://host:port` of a URL; without a host even the scheme may be a user name.
fn origin(url: &reqwest::Url) -> String {
    match (url.host_str(), url.port()) {
        (Some(host), Some(port)) => format!("{}://{host}:{port}", url.scheme()),
        (Some(host), None) => format!("{}://{host}", url.scheme()),
        (None, _) => "<a URL without a host>".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_output_names_variables_without_their_values() {
        let command = StdioCommand {
            program: "server".into(),
            env: vec![("API_KEY".into(), "sk-value".into())],
            ..StdioCommand::default()
        };
        let shown = format!("{command:?}");
        assert!(shown.contains("API_KEY"), "{shown}");
        assert!(!shown.contains("sk-value"), "{shown}");
    }

    #[test]
    fn only_https_leaves_this_machine() {
        for url in [
            "https://example.com/mcp",
            "http://localhost:8/mcp",
            "http://127.0.0.1/mcp",
            "http://[::1]:9/mcp",
        ] {
            assert!(check_url(url).is_ok(), "{url}");
        }
        for url in [
            "http://example.com/mcp",
            "http://localhost.example.com/",
            "http://localhost@example.com/",
            "ftp://localhost/",
            "not a url",
        ] {
            assert!(check_url(url).is_err(), "{url}");
        }
    }

    #[test]
    fn a_refused_url_is_reported_without_its_secrets() {
        for (url, shown) in [
            (
                "http://user:pw@example.com:81/mcp?key=abc#f",
                "http://example.com:81",
            ),
            ("ftp://user:pw@localhost/x", "ftp://localhost"),
            ("user:pw", "<a URL without a host>"),
            ("//user:pw@host", "<not a URL>"),
        ] {
            let message = check_url(url).map(|_| ()).map_err(|e| e.to_string());
            let expected = format!("`{shown}` must be https, or http to this machine");
            assert_eq!(message, Err(expected), "{url}");
        }
    }

    #[test]
    fn a_name_is_a_safe_prefix() {
        assert!(check_name("krishiv-1").is_ok());
        for name in ["", "A", "a_b", "a b", &"a".repeat(33)] {
            assert!(check_name(name).is_err(), "{name}");
        }
    }
}
