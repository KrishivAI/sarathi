// SPDX-License-Identifier: Apache-2.0
//! The committed format fixtures (`fixtures/log/v<N>/`). Every fixture of every format this reader supports must
//! load, rebuild every model request to its recorded hash, and resume. A format change adds a new directory and keeps
//! the old ones green: that is the "a log written by this commit is read by the next" test.
//!
//! A frozen format's directory holds `SHA256SUMS` (the `sha256sum` output for its `.jsonl` files): its fixtures can
//! no longer change in place, and regenerating them is refused. Before a format is frozen, regenerate its fixtures
//! with `SARATHI_LOG_WRITE_FIXTURES=1 cargo test -p sarathi-log fixtures`; never regenerate an older format's.

use std::path::{Path, PathBuf};

use sarathi_log::{
    Body, Durability, JsonlStore, Log, LogStore, MemoryStore, SegmentReason, Strategy,
    decode_header, fork, render_log, sha256_hex,
};
use sarathi_protocol::{RawJson, Role, Seq, Usage};

use crate::common::{Script, assemble, raw};

fn dir(version: u32) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("fixtures/log/v{version}"))
}

fn render(log: &Log) -> String {
    render_log(log).unwrap()
}

async fn session(store: &MemoryStore) -> Script {
    let h = store.create(1_764_057_600_000, None).await.unwrap();
    let mut s = Script::new(Log::new(h));
    s.prefix();
    s
}

async fn save(store: &MemoryStore, s: &Script) {
    let entries = s.log.entries().to_vec();
    store
        .append(s.log.header().session, Seq(1), entries, Durability::Durable)
        .await
        .unwrap();
}

/// Writes the current format's fixtures.
async fn write_fixtures(out: &Path) {
    std::fs::create_dir_all(out).unwrap();
    let store = MemoryStore::new();
    let write = |name: &str, text: &str| std::fs::write(out.join(name), text).unwrap();

    let mut plain = session(&store).await;
    plain.user("Make the header blue.");
    plain.request();
    plain.respond(r#"[{"type":"text","text":"Which blue?"}]"#, &[]);
    plain.end();
    write("plain.jsonl", &render(&plain.log));

    let mut tool = session(&store).await;
    tool.tool_turn("Make the header blue.", "toolu_01");
    let tool_text = render(&tool.log);
    write("tool.jsonl", &tool_text);

    // A streamed turn keeps the stream text; a pretty-printed body is stored escaped.
    let mut streamed = session(&store).await;
    streamed.user("hi");
    streamed.request();
    let body = "{\n  \"id\": \"msg_2\",\n  \"content\": [{\"type\": \"text\", \"text\": \"h\\u00e9\"}],\n  \"stop_reason\": \"end_turn\"\n}";
    let start = u32::try_from(body.find('[').unwrap()).unwrap();
    let end = u32::try_from(body.rfind(']').unwrap() + 1).unwrap();
    let r = streamed.push(Body::ModelResponse {
        body: RawJson::from_text(body).unwrap(),
        content: start..end,
        sse: Some("event: message_start\ndata: {\"type\":\"message_start\"}\n\n".into()),
        request_id: Some("req_2".into()),
        usage: Usage {
            input_tokens: 3,
            output_tokens: 2,
            ..Usage::default()
        },
    });
    streamed.push(Body::AssistantMessage {
        from: r.seq,
        calls: vec![],
    });
    streamed.end();
    write("streamed.jsonl", &render(&streamed.log));

    let mut compacted = session(&store).await;
    compacted.tool_turn("one", "toolu_01");
    compacted.tool_turn("two", "toolu_02");
    compacted.compact(vec![Seq(2), Seq(20)], Seq(1)..Seq(22));
    compacted.user("three");
    compacted.request();
    write("compaction.jsonl", &render(&compacted.log));

    // A server compaction: the marked request, its block copied into a seed slice, the segment it seeds.
    let mut server = session(&store).await;
    server.tool_turn("one", "toolu_01");
    let recipe = server
        .log
        .next_recipe(raw(
            r#"{"model":"m","max_tokens":1024,"compaction":{"type":"summarize"}}"#,
        ))
        .unwrap();
    let sha256 = sha256_hex(&assemble(&server.log.request_parts(&recipe).unwrap()));
    server.push(Body::ModelRequest {
        recipe,
        sha256,
        compaction: Some(Strategy::Server),
    });
    let block = r#"[{"type":"compaction","content":"Task one is done.","signature":"c2ln"}]"#;
    let body = format!(r#"{{"id":"msg_c","content":{block},"stop_reason":"compaction"}}"#);
    let start = u32::try_from(body.find('[').unwrap()).unwrap();
    let resp = server.push(Body::ModelResponse {
        content: start..start + u32::try_from(block.len()).unwrap(),
        body: RawJson::from_string(body).unwrap(),
        sse: None,
        request_id: Some("req_c".into()),
        usage: Usage::default(),
    });
    let seed = server.push(Body::SegmentSeed {
        role: Role::Assistant,
        content: raw(block),
        from: Some(resp.seq),
        calls: vec![],
    });
    server.push(Body::SegmentStart {
        reason: SegmentReason::Compaction,
        strategy: Some(Strategy::Server),
        seed: vec![seed.seq],
        replaces: Some(Seq(1)..seed.seq),
    });
    server.user("two");
    server.request();
    write("server-compaction.jsonl", &render(&server.log));

    let mut parent = session(&store).await;
    parent.tool_turn("one", "toolu_01");
    parent.tool_turn("two", "toolu_02");
    save(&store, &parent).await;
    let child = fork(
        &store,
        parent.log.header().session,
        Seq(11),
        1_764_057_700_000,
    )
    .await
    .unwrap();
    write("fork-parent.jsonl", &render(&parent.log));
    write(
        "fork-child.jsonl",
        &render(&store.load(child).await.unwrap().log),
    );

    // A later kind this reader does not know, not marked must_understand: kept and skipped.
    let mut unknown = render(&plain.log);
    let next = plain.log.next_seq().0;
    unknown.push_str(&format!(
        "{{\"seq\":{next},\"seg\":0,\"ts\":1764057600100,\"kind\":\"later.kind\",\"x\":[1e5]}}\n"
    ));
    write("unknown-kind.jsonl", &unknown);

    // A crash in the middle of the last line.
    let cut = tool_text.len() - 40;
    write("torn-tail.jsonl", &tool_text[..cut]);
}

#[tokio::test(flavor = "multi_thread")]
async fn fixtures_of_every_supported_format_load_rebuild_and_resume() {
    if std::env::var_os("SARATHI_LOG_WRITE_FIXTURES").is_some() {
        let current = dir(sarathi_log::FORMAT_VERSION);
        assert!(
            !current.join("SHA256SUMS").exists(),
            "format {} is frozen: a change needs format {} and its own fixture directory",
            sarathi_log::FORMAT_VERSION,
            sarathi_log::FORMAT_VERSION + 1
        );
        write_fixtures(&current).await;
    }
    let mut seen = 0;
    for version in sarathi_log::OLDEST_READABLE..=sarathi_log::FORMAT_VERSION {
        for path in jsonl_files(version) {
            check(&path).await;
            seen += 1;
        }
    }
    assert!(seen >= 9, "fixtures missing: {seen}");
}

fn jsonl_files(version: u32) -> Vec<PathBuf> {
    let mut files: Vec<_> = std::fs::read_dir(dir(version))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect();
    files.sort();
    files
}

/// The newest frozen format. Formats up to it are frozen (format 1 on 2026-12-10, `docs/design/log-format.md`).
const FROZEN_THROUGH: u32 = 1;

/// A frozen format's committed fixtures are byte for byte the ones its `SHA256SUMS` lists, and the manifest lists
/// every fixture. A frozen format's manifest is never rewritten.
#[test]
fn frozen_formats_keep_their_fixtures_byte_for_byte() {
    for version in 1..=sarathi_log::FORMAT_VERSION {
        let sums = dir(version).join("SHA256SUMS");
        let text = match std::fs::read_to_string(&sums) {
            Ok(text) => text,
            // Only a format that is not frozen yet may have no manifest.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && version > FROZEN_THROUGH => {
                continue;
            }
            Err(e) => panic!("format {version}'s SHA256SUMS cannot be read: {e}"),
        };
        let mut listed: Vec<(String, String)> = text
            .lines()
            .map(|l| {
                let (hash, name) = l.split_once("  ").unwrap_or_else(|| panic!("{l}"));
                (name.to_owned(), hash.to_owned())
            })
            .collect();
        listed.sort();
        let actual: Vec<(String, String)> = jsonl_files(version)
            .iter()
            .map(|p| {
                let name = p.file_name().unwrap().to_string_lossy().into_owned();
                (name, sha256_hex(&std::fs::read(p).unwrap()))
            })
            .collect();
        assert_eq!(
            listed, actual,
            "format {version}'s fixtures changed in place"
        );
    }
}

/// A reader of format N refuses the formats outside N-1..=N, through the store as a host meets them, and changes
/// nothing on disk. (Reading N-1 is the fixture test above: it reads every supported format's own fixtures.)
#[tokio::test(flavor = "multi_thread")]
async fn the_store_refuses_formats_outside_the_readable_window() {
    let text =
        std::fs::read_to_string(dir(sarathi_log::FORMAT_VERSION).join("plain.jsonl")).unwrap();
    let header = decode_header(text.lines().next().unwrap()).unwrap();
    let field = format!("{{\"sarathi_log\":{},", sarathi_log::FORMAT_VERSION);
    assert!(text.starts_with(&field), "{text}");
    for (version, readable) in [
        (sarathi_log::OLDEST_READABLE - 1, false),
        (sarathi_log::FORMAT_VERSION, true),
        (sarathi_log::FORMAT_VERSION + 1, false),
    ] {
        let root = tempfile::tempdir().unwrap();
        let store = JsonlStore::new(root.path());
        let copy = store.log_path(header.session);
        std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
        let changed = text.replacen(&field, &format!("{{\"sarathi_log\":{version},"), 1);
        std::fs::write(&copy, &changed).unwrap();
        let read = store.read(header.session).await;
        if readable {
            read.unwrap_or_else(|e| panic!("format {version}: {e}"));
        } else {
            let e = read
                .err()
                .unwrap_or_else(|| panic!("format {version} was read"));
            assert!(
                matches!(e, sarathi_log::LogError::Format(_)),
                "format {version}: {e}"
            );
            // Refused without touching the file.
            assert_eq!(std::fs::read_to_string(&copy).unwrap(), changed);
        }
    }
}

async fn check(path: &Path) {
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    let text = std::fs::read_to_string(path).unwrap();
    let header = decode_header(text.lines().next().unwrap()).unwrap();
    let root = tempfile::tempdir().unwrap();
    let store = JsonlStore::new(root.path());
    let copy = store.log_path(header.session);
    std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
    std::fs::write(&copy, &text).unwrap();
    let loaded = store.load(header.session).await.unwrap();
    let log = &loaded.log;
    log.verify_requests(&assemble)
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    if name == "torn-tail.jsonl" {
        let r = loaded.recovered.unwrap();
        assert!(r.repaired && r.truncated_bytes > 0, "{name}");
        return;
    }
    assert_eq!(loaded.recovered, None, "{name}");
    // This writer renders the same bytes: the format did not drift within its version.
    assert_eq!(render(log), text, "{name}");
    let resume = log.resume();
    assert!(
        resume
            .calls
            .iter()
            .all(|c| c.status != sarathi_log::CallStatus::StartedWrite),
        "{name}"
    );
    match name.as_str() {
        "compaction.jsonl" => {
            assert_eq!(log.projection().messages, [Seq(2), Seq(20), Seq(23)]);
            assert_eq!(resume.pending_model, Some(Seq(24)));
        }
        "server-compaction.jsonl" => {
            let p = log.projection().messages;
            assert_eq!(p.len(), 2, "{name}");
            assert!(matches!(
                log.get(p[0]).unwrap().body,
                Body::SegmentSeed { from: Some(_), .. }
            ));
            assert_eq!(
                resume.pending_model,
                Some(log.entries().last().unwrap().seq)
            );
        }
        "fork-child.jsonl" => {
            let from = log.header().forked_from.unwrap();
            assert_eq!(from.seq, Seq(11));
            // The header's digest is the parent's lines 1..=11 as the parent fixture holds them.
            let parent = std::fs::read_to_string(path.with_file_name("fork-parent.jsonl")).unwrap();
            let parent_header = decode_header(parent.lines().next().unwrap()).unwrap();
            assert_eq!(from.session, parent_header.session);
            let lines: String = parent
                .lines()
                .skip(1)
                .take(11)
                .map(|l| format!("{l}\n"))
                .collect();
            assert_eq!(sha256_hex(lines.as_bytes()), from.sha256.to_string());
            assert_eq!(log.lines_sha256(Seq(11)).unwrap(), from.sha256);
            assert!(resume.at_boundary());
        }
        "unknown-kind.jsonl" => {
            assert_eq!(
                log.entries().last().unwrap().body.kind().as_str(),
                "later.kind"
            );
            assert!(resume.at_boundary());
        }
        _ => assert!(resume.at_boundary(), "{name}"),
    }
}
