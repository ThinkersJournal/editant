# editant-core

The library behind EditAnt, an MCP server for editing Markdown vaults. It has no async or MCP dependencies.

- **Section-addressed patches** that change only the bytes they address (`patch_sections`).
- **Atomic multi-file transactions** with a write-ahead undo journal and crash recovery (`Vault::commit_batch`).
- **Token-bound preview and apply** (`preview::preview`, `preview::apply`): apply writes exactly what was previewed, or refuses with `STALE`.
- A vault jail (`Vault`), frontmatter edits, literal text replacement, link rewriting and an optional AnalysAnt claim-ledger writer.

```rust
use editant_core::preview::{apply, preview};
use editant_core::{Code, Edit, Operation, Scope};

let note = "## Plan\n\nold\n\n## Notes\n\nkeep\n";
let edit = Edit {
    heading_path: vec!["Plan".to_string()],
    operation: Some(Operation::Replace),
    scope: Scope::Section,
    content: Some("new\n".to_string()),
    ..Edit::default()
};

// Preview: nothing is written; you get the result, a diff and a token.
let p = preview("n.md", note, &[edit.clone()]).unwrap();
assert!(p.diff.contains("+new"));

// Apply: the same edits and the token give back exactly the previewed text ...
let out = apply("n.md", note, &[edit.clone()], &p.token).unwrap();
assert!(out.contains("new") && out.contains("keep"));

// ... and a note that changed since the preview is refused, not overwritten.
let err = apply("n.md", "## Plan\n\nsomeone else\n\n## Notes\n\nkeep\n", &[edit], &p.token).unwrap_err();
assert_eq!(err.code, Code::Stale);
```

Line endings: CRLF and a BOM are kept (only the edited text changes) and a note with mixed endings is refused.

## Licence

`MIT`. EditAnt is a renamed fork of [zekaizer/md-mcp](https://github.com/zekaizer/md-mcp) by Luke Lee, whose manifest
declares MIT; see `THIRD-PARTY.md` (shipped in this package) for the notice, the commit taken and what changed.
