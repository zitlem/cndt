// SPDX-License-Identifier: AGPL-3.0-or-later
//! The post script hook (decision 0037).

#![allow(clippy::expect_used, clippy::panic)]

use cndt_cam_core::{Move, Operation, Program, Step};
use cndt_geom::Point3;
use cndt_post::{Post, PostError};

const BASE: &str = include_str!("../../../posts/fanuc-mill.toml");

fn with(script: &str) -> Result<Post, PostError> {
    Post::from_toml(&format!(
        "script = '''\n{script}\n'''\n\
         [post]\nextends = \"fanuc-mill\"\nid = \"mine\"\nname = \"Mine\"\nversion = \"1\"\n"
    ))
}

fn program() -> Program {
    Program {
        number: 1,
        name: String::from("t"),
        work_offset: 1,
        operations: vec![Operation {
            name: String::from("move"),
            steps: vec![Step::Move(Move::Rapid {
                to: Point3::new(1.0, 2.0, 30.0),
            })],
        }],
    }
}

fn post(script: &str) -> Result<String, PostError> {
    with(script)?.run(&program(), "1.0.0")
}

fn refusal(script: &str) -> String {
    match post(script) {
        Ok(output) => panic!("posted: {output}"),
        Err(error) => error.to_string(),
    }
}

#[test]
fn a_script_rewrites_blocks_and_adds_header_comments() {
    let output = post(
        r#"fn header() { ["shop 7"] }
           fn block(line) { if line == "M30" { "M99" } else { line } }"#,
    )
    .expect("posts");
    assert!(
        output.contains("M99") && !output.contains("M30"),
        "{output}"
    );
    assert!(output.contains("(SHOP 7)"), "{output}");
    assert!(output.contains("(UNVERIFIED POST"), "{output}");
    assert!(output.contains("(POST HAS A SCRIPT"), "{output}");
}

#[test]
fn an_identity_script_changes_only_the_header() {
    let plain = Post::from_toml(BASE)
        .and_then(|p| p.run(&program(), "1.0.0"))
        .expect("posts");
    let scripted = post("fn block(line) { line }").expect("posts");
    let blocks = |text: &str| {
        text.lines()
            .filter(|l| !l.starts_with('('))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(blocks(&plain), blocks(&scripted));
}

#[test]
fn blocks_cannot_be_removed_or_added() {
    assert!(refusal("fn block(line) { \"\" }").contains("cannot be removed"));
    assert!(refusal("fn block(line) { line + \"\\nM0\" }").contains("cannot be added"));
    assert!(refusal("fn block(line) { 1 }").contains("must return a string"));
}

#[test]
fn each_limit_refuses_with_a_message() {
    for (script, word) in [
        ("fn block(line) { loop {} }", "operations"),
        ("fn block(line) { block(line) }", "Stack"),
        (
            "fn block(line) { let s = \"x\"; for i in 0..20 { s += s; } s }",
            "string",
        ),
        (
            "fn block(line) { let a = []; for i in 0..1000 { a.push(i); } line }",
            "array",
        ),
    ] {
        let message = refusal(script);
        assert!(
            message.to_lowercase().contains(&word.to_lowercase()),
            "{script}: {message}"
        );
    }
}

#[test]
fn a_script_has_no_files_clock_modules_floats_or_sleep() {
    for script in [
        "fn block(line) { open_file(\"/etc/passwd\") }",
        "fn block(line) { timestamp(); line }",
        "fn block(line) { import \"x\" as y; line }",
        "fn block(line) { let a = 1.5; line }",
        "fn block(line) { eval(\"1\"); line }",
        "fn block(line) { sleep(1); line }",
    ] {
        assert!(post(script).is_err(), "{script}");
    }
}

#[test]
fn a_bad_script_fails_when_the_post_loads() {
    assert!(with("fn block(line) {").is_err());
    assert!(with("fn other() { 1 }").is_err());
}
