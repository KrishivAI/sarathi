// SPDX-License-Identifier: Apache-2.0
//! Offline evaluation of a harness (layer S4): brief files, cassette files, the record and replay decorators over a
//! model caller, the brief runner and its acceptance check, per-run metrics, spend caps, passes, the kill-line rule and
//! the report. Nothing here makes a model call unless a caller hands it a harness or a caller that does.

pub mod audit;
pub mod brief;
pub mod caller;
pub mod cassette;
pub mod config;
pub mod docs_sync;
pub mod expect;
pub mod killline;
pub mod ladder;
pub mod measure;
pub mod metrics;
pub mod pass;
pub mod report;
pub mod runner;
pub mod seo;
pub mod structural;
pub mod writing;

/// Compiles and runs the README's example.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;
