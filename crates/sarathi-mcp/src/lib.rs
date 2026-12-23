// SPDX-License-Identifier: Apache-2.0
//! Client for Model Context Protocol servers: their tools as Sarathi tools.
//!
//! A server is untrusted input. Its tools are writing tools unless the caller names them as
//! read-only, its text is size-capped, and a child process gets a small environment.
//! See `docs/design/mcp.md`.
#![forbid(unsafe_code)]

mod server;
mod tool;

pub use server::{McpError, McpServer, ServerOptions, StdioCommand};
pub use tool::{McpTool, Skipped};
