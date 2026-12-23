// SPDX-License-Identifier: MIT
//! A vault opened read-only previews edits but never applies them, in a plain vault and in an AnalysAnt project.
//!
//! The refusal is guarded in three places (`apply_sections`, `commit_batch`, `write_atomic`), each answering `READ_ONLY`,
//! so removing one or two leaves these tests green; making `ensure_writable` never refuse fails both.

use editant::{Code, Edit, Operation, Scope, Vault};

fn replace_body(heading: &str, content: &str) -> Edit {
    Edit {
        heading_path: vec![heading.to_string()],
        operation: Some(Operation::Replace),
        scope: Scope::Body,
        content: Some(content.to_string()),
        ..Edit::default()
    }
}

fn run(with_analysant_dir: bool) {
    let dir = tempfile::tempdir().unwrap();
    if with_analysant_dir {
        std::fs::create_dir(dir.path().join(".analysant")).unwrap();
    }
    let note = "# A\n\nold\n";
    std::fs::write(dir.path().join("n.md"), note).unwrap();
    let edits = [replace_body("A", "new\n")];

    let vault = Vault::open_read_only(dir.path()).unwrap();
    let preview = vault
        .preview_sections("n.md", &edits)
        .expect("a read-only vault previews");
    let err = vault
        .apply_sections("n.md", &edits, &preview.token)
        .expect_err("a read-only vault refuses to apply");
    assert_eq!(err.code, Code::ReadOnly, "got: {err}");

    assert_eq!(
        std::fs::read_to_string(dir.path().join("n.md")).unwrap(),
        note
    );
    assert!(!dir.path().join(".analysant/ledger.jsonl").exists());
    assert!(!dir.path().join(".analysant/ledger.lock").exists());

    // The same token applies once the vault is opened for writing.
    let writable = Vault::open(dir.path()).unwrap();
    writable
        .apply_sections("n.md", &edits, &preview.token)
        .expect("the token is still good");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("n.md")).unwrap(),
        "# A\n\nnew\n"
    );
}

#[test]
fn a_read_only_vault_previews_but_does_not_apply() {
    run(false);
}

#[test]
fn a_read_only_analysant_project_does_not_apply_or_touch_its_ledger() {
    run(true);
}
