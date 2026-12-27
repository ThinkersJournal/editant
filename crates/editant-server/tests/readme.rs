// SPDX-License-Identifier: MIT
//! The README's claims that a test can check: the tool lists match what the server advertises, and the command-line
//! flags it shows exist.

use editant::Vault;
use editant_server::EditantServer;
use rmcp::{ServiceExt, serve_client};

/// Backticked words in the Tools section that are arguments, not tools.
const NOT_TOOLS: [&str; 1] = ["expected_hash"];

fn readme() -> String {
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    for p in [here.join("README.md"), here.join("../../README.md")] {
        if let Ok(s) = std::fs::read_to_string(&p) {
            return s;
        }
    }
    panic!("README.md not found next to the crate or at the workspace root");
}

/// The backticked identifiers of the "### Tools" section that look like tool names.
fn readme_tool_names() -> Vec<String> {
    let text = readme();
    let start = text.find("### Tools").expect("README has a Tools section");
    let end = text[start..]
        .find("\n### Preview")
        .map_or(text.len(), |i| start + i);
    let mut names: Vec<String> = text[start..end]
        .split('`')
        .skip(1)
        .step_by(2)
        .filter(|s| {
            !NOT_TOOLS.contains(s)
                && s.contains('_')
                && s.chars().all(|c| c.is_ascii_lowercase() || c == '_')
        })
        .map(str::to_string)
        .collect();
    names.sort();
    names.dedup();
    names
}

#[tokio::test]
async fn every_tool_the_readme_names_is_advertised_by_the_server() {
    let dir = tempfile::tempdir().unwrap();
    let server = EditantServer::new(Vault::open(dir.path()).unwrap());
    let (c, s) = tokio::io::duplex(16 * 1024);
    tokio::spawn(async move {
        if let Ok(r) = server.serve(s).await {
            r.waiting().await.ok();
        }
    });
    let client = serve_client((), c).await.unwrap();
    let advertised: Vec<String> = client
        .list_all_tools()
        .await
        .unwrap()
        .iter()
        .map(|t| t.name.to_string())
        .collect();
    let named = readme_tool_names();
    assert!(
        named.len() >= 10,
        "found only {named:?}: the README parse is broken"
    );
    for n in &named {
        // `sync_vault` is documented as appearing only with git sync.
        if n != "sync_vault" {
            assert!(
                advertised.contains(n),
                "README names `{n}`, the server does not advertise it"
            );
        }
    }
    for a in &advertised {
        assert!(
            named.contains(a),
            "the server advertises `{a}`, the README does not name it"
        );
    }
}

#[test]
fn the_flags_the_readme_shows_exist() {
    let help = std::process::Command::new(env!("CARGO_BIN_EXE_editant-server"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(help.status.success());
    let help = String::from_utf8_lossy(&help.stdout);
    let text = readme();
    let mut seen = 0;
    for flag in [
        "--stdio",
        "--vault",
        "--read-only",
        "--http",
        "--http-addr",
        "--http-token-file",
    ] {
        if text.contains(flag) {
            seen += 1;
            assert!(
                help.contains(flag),
                "README shows {flag}, --help does not list it"
            );
        }
    }
    assert!(seen >= 5, "the README parse found only {seen} of the flags");
}

/// The ```json blocks of the README, in order, each parsed. The placeholder for
/// "the same edits" in the apply example is emptied first.
fn readme_json_blocks() -> Vec<serde_json::Value> {
    let text = readme().replace("\r\n", "\n");
    let mut blocks = Vec::new();
    let mut rest = text.as_str();
    while let Some(i) = rest.find("```json\n") {
        let body = &rest[i + "```json\n".len()..];
        let end = body.find("```").expect("a json block is closed");
        let source = body[..end].replace("...the same edits...", "");
        blocks.push(
            serde_json::from_str(&source)
                .unwrap_or_else(|e| panic!("a README json block does not parse: {e}\n{source}")),
        );
        rest = &body[end + 3..];
    }
    blocks
}

#[test]
fn the_json_examples_in_the_readme_parse_and_say_what_the_text_says() {
    let blocks = readme_json_blocks();
    assert_eq!(blocks.len(), 3, "the README has three json examples");
    let entry = &blocks[0]["mcpServers"]["editant"];
    assert_eq!(entry["command"], "editant-server");
    assert_eq!(entry["args"][0], "--stdio");
    assert_eq!(blocks[1]["name"], "preview_sections");
    assert_eq!(blocks[1]["arguments"]["edits"][0]["operation"], "replace");
    assert_eq!(blocks[2]["name"], "apply_sections");
    assert!(blocks[2]["arguments"]["token"].is_string());
}
