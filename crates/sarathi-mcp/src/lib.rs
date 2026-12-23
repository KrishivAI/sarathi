// SPDX-License-Identifier: Apache-2.0
//! Model Context Protocol, both sides: servers' tools as Sarathi tools, and Sarathi tools served.
//!
//! A server is untrusted input. Its tools are writing tools unless the caller names them as
//! read-only, its text is size-capped, and a child process gets a small environment.
//! See `docs/design/mcp.md`.
#![forbid(unsafe_code)]

mod serve;
mod server;
mod tool;

pub use serve::{McpService, ServeError, ServeOptions};
pub use server::{McpError, McpServer, ServerOptions, StdioCommand};
pub use tool::{McpTool, Skipped};
