// SPDX-License-Identifier: Apache-2.0
//! Offline evaluation of a harness (layer S4): brief files, cassette files, the record and replay decorators over a
//! model caller, the brief runner and its acceptance check, per-run metrics, spend caps, passes, the kill-line rule and
//! the report. Nothing here makes a model call unless a caller hands it a harness or a caller that does.

pub mod access;
pub mod admin;
pub mod aeo;
pub mod ask;
pub mod audit;
pub mod brief;
pub mod caller;
pub mod cassette;
pub mod config;
pub mod docs_sync;
pub mod expect;
pub mod fact_check;
pub mod feed;
pub mod freshness;
pub mod host;
pub mod import;
pub mod insights;
pub mod killline;
mod known;
pub mod ladder;
pub mod measure;
pub mod metrics;
pub mod newsroom;
pub mod page;
pub mod pass;
pub mod report;
pub mod research;
pub mod runner;
pub mod seo;
pub mod social;
pub mod structural;
pub mod summary;
pub mod translation;
pub mod triage;
pub mod writing;

/// Compiles and runs the README's example.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;
