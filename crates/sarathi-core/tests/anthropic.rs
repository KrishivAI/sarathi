// SPDX-License-Identifier: Apache-2.0
//! The driver on the Anthropic Messages API over HTTP: a context check close to the compaction point counts the
//! request's tokens with `count_tokens` and goes on with the count, not the estimate. With a price, the caller's
//! answers reach the spend cap.

#![expect(clippy::unwrap_used, clippy::panic, reason = "test code")]

pub mod common;

use std::sync::{Arc, Mutex};

use common::*;
use sarathi_core::anthropic::AnthropicCaller;
use sarathi_core::driver::{Compactor, ContextProfile, Driver};
use sarathi_core::{ModelProfile, Price};
use sarathi_protocol::{Event, Outcome};
use sarathi_provider::{Chain, Client, Slot, Target};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// A server answering `count_tokens` with `count` and each other request with the next of `answers`; it keeps the
/// path of every request, in order.
async fn serve(count: u64, answers: Vec<String>) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let paths = Arc::new(Mutex::new(Vec::new()));
    let seen = paths.clone();
    let answers = Arc::new(Mutex::new(answers.into_iter()));
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let seen = seen.clone();
            let answers = answers.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let path = loop {
                    let k = sock.read(&mut tmp).await.unwrap();
                    buf.extend_from_slice(&tmp[..k]);
                    let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
                        continue;
                    };
                    let head = String::from_utf8_lossy(&buf[..end]).to_ascii_lowercase();
                    let len: usize = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length: "))
                        .unwrap()
                        .trim()
                        .parse()
                        .unwrap();
                    if buf.len() >= end + 4 + len {
                        break head.split(' ').nth(1).unwrap().to_owned();
                    }
                };
                let answer = if path.ends_with("/count_tokens") {
                    format!(r#"{{"input_tokens":{count}}}"#)
                } else {
                    answers.lock().unwrap().next().unwrap()
                };
                seen.lock().unwrap().push(path);
                let resp = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
                    answer.len()
                );
                sock.write_all(resp.as_bytes()).await.unwrap();
            });
        }
    });
    (url, paths)
}

/// A Messages answer saying `text` that reports `input` input tokens.
fn said(text: &str, input: u64) -> String {
    format!(
        r#"{{"id":"msg_01","type":"message","role":"assistant","model":"m-1","content":[{{"type":"text","text":"{text}"}}],"stop_reason":"end_turn","usage":{{"input_tokens":{input},"output_tokens":5}}}}"#
    )
}

#[tokio::test]
async fn a_check_near_the_compaction_point_counts_with_the_endpoint_and_goes_on_with_the_count() {
    // The limit is 800 and compaction is due at 600. The first answer reports 600 input tokens, so the estimate
    // for the next request is just past the compaction point; the endpoint counts 100, well under it.
    let (url, paths) = serve(100, vec![said("Hello.", 600), said("Second.", 120)]).await;
    let client = Client::new(Target::anthropic("k").with_base_url(url)).unwrap();
    let chain = Chain::new(vec![Slot::new("main", client, "m-1")]).unwrap();
    let mut context = ContextProfile::new(1000, 200);
    context.compactor = Compactor::Server;
    let config = config(ModelProfile::native())
        .with_limits(limits(10))
        .with_context(context);
    let caller = AnthropicCaller::new(chain, 256).unwrap();
    let (mut d, _) = Driver::new(
        config,
        Shared::default(),
        caller,
        TestTools::default(),
        Host(None),
    )
    .await
    .unwrap();
    let first = d.run_turn(user("Hi."), &mut |_| {}).await.unwrap();
    assert_eq!(first.outcome, Outcome::Finished);
    let second = d.run_turn(user("Next."), &mut |_| {}).await.unwrap();
    assert_eq!(second.outcome, Outcome::Finished);
    assert_eq!(second.reply.as_deref(), Some("Second."));
    assert_eq!(
        *paths.lock().unwrap(),
        vec!["/v1/messages", "/v1/messages/count_tokens", "/v1/messages"],
        "counted, then sent without a compaction call"
    );
    check_log(d.log());
}

/// Runs a turn whose first answer calls a tool, with a cap of 1,000 micro-dollars; its outcome, the reported costs
/// and the number of model calls.
async fn capped_turn(price: Option<Price>) -> (Outcome, Vec<Option<u64>>, usize) {
    let call = r#"{"id":"msg_01","type":"message","role":"assistant","model":"m-1","content":[{"type":"tool_use","id":"toolu_1","name":"look","input":{}}],"stop_reason":"tool_use","usage":{"input_tokens":100,"output_tokens":10,"cache_read_input_tokens":1000,"cache_creation_input_tokens":200}}"#;
    let (url, paths) = serve(0, vec![call.to_owned(), said("Done.", 1)]).await;
    let client = Client::new(Target::anthropic("k").with_base_url(url)).unwrap();
    let chain = Chain::new(vec![Slot::new("main", client, "m-1")]).unwrap();
    let mut limits = limits(10);
    limits.max_cost_micros = Some(1_000);
    let mut caller = AnthropicCaller::new(chain, 256).unwrap();
    if let Some(price) = price {
        caller = caller.with_price(price);
    }
    let (mut d, _) = Driver::new(
        config(ModelProfile::native()).with_limits(limits),
        Shared::default(),
        caller,
        TestTools::default(),
        Host(None),
    )
    .await
    .unwrap();
    let mut costs = Vec::new();
    let end = d
        .run_turn(user("Look."), &mut |e| {
            if let Event::Usage { cost_micros, .. } = e {
                costs.push(cost_micros);
            }
        })
        .await
        .unwrap();
    check_log(d.log());
    let calls = paths.lock().unwrap().len();
    (end.outcome, costs, calls)
}

#[tokio::test]
async fn a_priced_caller_reaches_the_spend_cap_and_an_unpriced_one_does_not() {
    // 100 x 3 + 10 x 15 + 1,000 x 0.3 + 200 x 3.75 = 1,500 micro-dollars.
    let price = Price::new(3_000_000, 15_000_000)
        .with_cached_input(300_000)
        .with_cache_write(3_750_000);
    assert_eq!(
        capped_turn(Some(price)).await,
        (Outcome::RanOut, vec![Some(1_500)], 1)
    );
    assert_eq!(
        capped_turn(None).await,
        (Outcome::Finished, vec![None, None], 2)
    );
}
