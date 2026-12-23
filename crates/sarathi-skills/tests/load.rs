// SPDX-License-Identifier: Apache-2.0
//! The loaders over real directories.
#![expect(clippy::unwrap_used, reason = "tests")]

use std::fs;
use std::path::Path;

use sarathi_skills::{
    LoadError, MAX_FILE_BYTES, load_agents, load_instructions, load_skills, parse_agent,
    parse_skill,
};

fn write(root: &Path, file: &str, text: &str) {
    let path = root.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn skill(name: &str) -> String {
    format!("---\nname: {name}\ndescription: does {name}\n---\nSteps.\n")
}

#[test]
fn skills_are_sorted_and_the_first_root_wins() {
    let tmp = tempfile::tempdir().unwrap();
    let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
    write(&a, "zeta/SKILL.md", &skill("zeta"));
    write(&a, "alpha/SKILL.md", &skill("alpha"));
    write(&a, "notes/README.md", "not a skill");
    write(&b, "alpha/SKILL.md", &skill("alpha"));
    write(&b, "wrong-dir/SKILL.md", &skill("other"));

    let got = load_skills(&[a.clone(), b, tmp.path().join("absent")]);
    let names: Vec<_> = got.items.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["alpha", "zeta"]);
    assert_eq!(got.items[0].body, "Steps.");
    assert_eq!(got.items[0].dir, fs::canonicalize(a).unwrap().join("alpha"));
    assert_eq!(got.problems.len(), 2);
    assert!(matches!(&got.problems[0].error, LoadError::Duplicate(n) if n == "alpha"));
    assert!(matches!(
        got.problems[1].error,
        LoadError::Field { field: "name", .. }
    ));
}

#[test]
fn every_skill_field_and_rule() {
    let got = parse_skill(
        "---\nname: a1\ndescription: >\n  folded\n  text\nlicense: MIT\ncompatibility: git\n\
         metadata:\n  version: \"1.0\"\nallowed-tools: Bash(git add *) Read\nunknown:\n  a:\n    b: 1\n---\n",
    )
    .unwrap();
    assert_eq!(got.description, "folded text");
    assert_eq!(got.license.as_deref(), Some("MIT"));
    assert_eq!(got.compatibility.as_deref(), Some("git"));
    assert_eq!(got.metadata, [("version".to_owned(), "1.0".to_owned())]);
    assert_eq!(got.allowed_tools, ["Bash(git add *)", "Read"]);

    let long = "x".repeat(1025);
    for (front, bad) in [
        ("description: d".to_owned(), "name"),
        ("name: A\ndescription: d".to_owned(), "name"),
        ("name: -a\ndescription: d".to_owned(), "name"),
        ("name: a--b\ndescription: d".to_owned(), "name"),
        (format!("name: {}\ndescription: d", "a".repeat(65)), "name"),
        ("name: a".to_owned(), "description"),
        (format!("name: a\ndescription: {long}"), "description"),
        (
            format!("name: a\ndescription: d\ncompatibility: {long}"),
            "compatibility",
        ),
        (
            "name: a\ndescription: d\nmetadata: x".to_owned(),
            "metadata",
        ),
        (
            "name: a\ndescription: d\nallowed-tools:\n  k: v".to_owned(),
            "allowed-tools",
        ),
        ("name:\n  - a\ndescription: d".to_owned(), "name"),
    ] {
        let got = parse_skill(&format!("---\n{front}\n---\n"));
        assert!(
            matches!(&got, Err(LoadError::Field { field, .. }) if *field == bad),
            "{front:?}: {got:?}"
        );
    }
}

#[test]
fn agent_tools_absent_empty_and_listed_differ() {
    let parse = |extra: &str| {
        parse_agent(&format!(
            "---\nname: r\ndescription: d\n{extra}---\nPrompt\n"
        ))
        .unwrap()
    };
    assert_eq!(parse("").tools, None);
    assert_eq!(parse("tools:\n").tools, Some(vec![]));
    assert_eq!(parse("tools: []\n").tools, Some(vec![]));
    let got = parse("tools: Read, Agent(a, b)\ndisallowedTools:\n  - Bash\nmodel: inherit\n");
    assert_eq!(got.tools.unwrap(), ["Read", "Agent(a, b)"]);
    assert_eq!(got.disallowed_tools, ["Bash"]);
    assert_eq!(got.model.as_deref(), Some("inherit"));
    assert_eq!(got.prompt, "Prompt");

    for bad in ["tools:\n  Read: yes\n", "disallowedTools: {a: 1}\n"] {
        let text = format!("---\nname: r\ndescription: d\n{bad}---\n");
        assert!(
            matches!(parse_agent(&text), Err(LoadError::Field { .. })),
            "{bad:?}"
        );
    }
    let colon = "---\nname: a:b\ndescription: d\n---\n";
    assert!(matches!(
        parse_agent(colon),
        Err(LoadError::Field { field: "name", .. })
    ));
}

#[test]
fn agents_come_from_markdown_files() {
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "any-file-name.md",
        "---\nname: b\ndescription: d\n---\n",
    );
    write(tmp.path(), "a.md", "---\nname: a\ndescription: d\n---\n");
    write(tmp.path(), "a.txt", "ignored");
    write(tmp.path(), "broken.md", "no frontmatter");
    let got = load_agents(&[tmp.path().to_owned()]);
    let names: Vec<_> = got.items.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["a", "b"]);
    assert!(matches!(got.problems[..], [ref p] if matches!(p.error, LoadError::NoFrontmatter)));
}

#[test]
fn large_files_and_links_out_of_the_root_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("root");
    write(
        &root,
        "big.md",
        &"x".repeat(usize::try_from(MAX_FILE_BYTES).unwrap() + 1),
    );
    write(
        tmp.path(),
        "secret.md",
        "---\nname: s\ndescription: d\n---\n",
    );
    #[cfg(unix)]
    std::os::unix::fs::symlink(tmp.path().join("secret.md"), root.join("link.md")).unwrap();
    let got = load_agents(&[root]);
    assert!(got.items.is_empty());
    assert!(matches!(got.problems[0].error, LoadError::TooLarge));
    #[cfg(unix)]
    assert!(matches!(got.problems[1].error, LoadError::OutsideRoot));
}

#[test]
fn instructions_run_from_the_root_to_the_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("p");
    write(&root, "AGENTS.md", "root");
    write(&root, "a/b/AGENTS.md", "leaf");
    write(tmp.path(), "AGENTS.md", "above the root");
    let got = load_instructions(&root, &root.join("a/b")).unwrap();
    let texts: Vec<_> = got.iter().map(|i| i.text.as_str()).collect();
    assert_eq!(texts, ["root", "leaf"]);
    assert!(matches!(
        load_instructions(&root, tmp.path()),
        Err(LoadError::OutsideRoot)
    ));
}

#[test]
fn an_open_quote_is_refused_and_body_indentation_stays() {
    let front = |extra: &str| format!("---\nname: a\ndescription: d\n{extra}---\n");
    assert!(matches!(
        parse_agent(&front("disallowedTools: Bash(echo 'x), Write\n")),
        Err(LoadError::Field {
            field: "disallowedTools",
            ..
        })
    ));
    assert!(matches!(
        parse_skill(&front("allowed-tools: Bash(echo \"x) Read\n")),
        Err(LoadError::Field {
            field: "allowed-tools",
            ..
        })
    ));
    let text = front("") + "\n  \n    code();\n\n";
    assert_eq!(parse_agent(&text).unwrap().prompt, "    code();");
    assert_eq!(parse_skill(&text).unwrap().body, "    code();");
}
