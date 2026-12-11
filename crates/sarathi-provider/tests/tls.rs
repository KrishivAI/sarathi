// SPDX-License-Identifier: Apache-2.0
//! The TLS the client offers on the wire: post-quantum key exchange (X25519MLKEM768) comes first.
#![expect(clippy::unwrap_used, reason = "test code")]

use std::time::Duration;

use rustls::NamedGroup;
use rustls::server::Acceptor;
use sarathi_provider::{ChatRequest, Client, Target};
use tokio::io::AsyncReadExt;
use tokio::net::TcpListener;

/// Reads one ClientHello from the first connection and returns its supported groups, in the client's order.
async fn client_hello_groups(listener: TcpListener) -> Vec<NamedGroup> {
    let (mut socket, _) = listener.accept().await.unwrap();
    let mut acceptor = Acceptor::default();
    let mut buf = vec![0_u8; 16 * 1024];
    loop {
        let n = socket.read(&mut buf).await.unwrap();
        assert!(
            n > 0,
            "the connection closed before a whole ClientHello arrived"
        );
        acceptor.read_tls(&mut &buf[..n]).unwrap();
        if let Some(accepted) = acceptor.accept().map_err(|(e, _)| e).unwrap() {
            return accepted.client_hello().named_groups().unwrap().to_vec();
        }
    }
}

#[tokio::test]
async fn the_client_prefers_post_quantum_key_exchange() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(client_hello_groups(listener));

    // Built like `Client::new` builds its own (default TLS backend, no redirects), but with no proxy: an HTTPS_PROXY
    // in the environment would otherwise take the request away from the local listener. The post-quantum preference
    // is a crate feature of the TLS stack, so it is the same for both.
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
        .unwrap();
    let client = Client::new(Target::openai_compatible(
        format!("https://localhost:{port}/v1"),
        "k",
    ))
    .unwrap()
    .with_http(http)
    .with_timeout(Duration::from_secs(10));
    // The server only reads the ClientHello and hangs up, so the call fails; the groups it offered are the point.
    let call = tokio::spawn(async move { client.chat(ChatRequest::new("m").user("hi")).await });

    let groups = tokio::time::timeout(Duration::from_secs(10), server)
        .await
        .unwrap()
        .unwrap();
    assert!(call.await.unwrap().is_err());
    assert_eq!(
        groups.first(),
        Some(&NamedGroup::X25519MLKEM768),
        "the first offered group must be post-quantum; offered: {groups:?}"
    );
}
