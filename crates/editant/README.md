# editant

The library behind EditAnt, an MCP server for editing Markdown vaults. It has no async or MCP dependencies. Add it with `cargo add editant`; the examples below also use `tempfile` (a dev-dependency). Every type named here (`Edit`, `Operation`, `Scope`, `Destination`, `Position`, `Vault`, `Code`) is exported from the crate root; `preview` and `apply` live in `editant::preview`.

- **Section-addressed patches** that change only the bytes they address (`patch_sections`).
- **Atomic multi-file transactions** with a write-ahead undo journal and crash recovery (`Vault::commit_batch`).
- **Token-bound preview and apply** (`preview::preview`, `preview::apply`): apply writes exactly what was previewed, or refuses with `STALE`.
- A vault jail (`Vault`), frontmatter edits, literal text replacement, link rewriting and an optional AnalysAnt claim-ledger writer.

```rust
use editant::preview::{apply, preview};
use editant::{Code, Edit, Operation, Scope};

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
assert_eq!(p.diff, "-old\n+new\n");

// Apply: the same edits and the token give back exactly the previewed text ...
let out = apply("n.md", note, &[edit.clone()], &p.token).unwrap();
assert_eq!(out, "## Plan\n\nnew\n\n## Notes\n\nkeep\n");

// ... and a note that changed since the preview is refused, not overwritten.
let err = apply("n.md", "## Plan\n\nsomeone else\n\n## Notes\n\nkeep\n", &[edit], &p.token).unwrap_err();
assert_eq!(err.code, Code::Stale);
```

Notes on the example:

- `preview` and `apply` are pure: they take the note's text and return text, and touch no file. The first argument is only the note's path as a label (relative to your vault root, as you name it); it is bound into the token, so the token for `a.md` is refused for `b.md`. To write the result through a vault use `Vault::preview_sections` and `Vault::apply_sections` (see "Writing through a vault" below); they journal the write and keep the AnalysAnt ledger in step when the vault has a `.analysant/` directory.
- The token (an opaque string starting `pv1-`) binds the note's content (after line-ending normalisation), the edits and the path (through a vault also the ledger and the project mode), and holds no clock, so it does not expire; it is plain text and safe to keep or send. `STALE` means one of those changed; preview again.
- `Edit::heading_path` lists heading titles from the top (`["Plan"]` for `## Plan`). `Operation` is `Replace`, `Append`, `Delete`, `InsertBefore`, `InsertAfter`, `Rename` or `Move`; `Scope::Body` is the lead text only, `Scope::Section` includes subsections. `Rename` needs `new_heading: Option<String>`; `Move` needs `destination: Option<Destination>` (`Destination { heading_path: Vec<String>, occurrence: Option<usize>, position: Position }`, with `Position::Before` or `Position::After`; `occurrence` is 1-based and `None` means the path must name exactly one heading, otherwise the edit is refused as ambiguous); `Rename` and `Move` ignore `scope` (a move carries the whole section); `Replace`, `Append`, `InsertBefore` and `InsertAfter` need `content`; `Delete` needs none. Full field list: the `Edit` type on docs.rs.
- `p.diff` is a plain line diff: `-` removed, `+` added, no headers. `preview` fails with a `Vec<BatchError>` (each has the edit's `index` and an `error`); `apply` fails with an `Error` that has `.code` and `.message`.
- The AnalysAnt ledger writer uses the `analysant-core` crate, a plain dependency (there is no Cargo feature to turn it off).

Line endings: CRLF and a BOM are kept (only the edited text changes) and a note with mixed endings is refused with `Code::Encoding`.

## Writing through a vault

```rust
use editant::{Edit, Operation, Scope, Vault};

let dir = tempfile::tempdir().unwrap();
let vault = Vault::open(dir.path()).unwrap();
vault.write_atomic("n.md", b"## Plan\n\nold\n").unwrap();

let edit = Edit {
    heading_path: vec!["Plan".to_string()],
    operation: Some(Operation::Replace),
    scope: Scope::Section,
    content: Some("new\n".to_string()),
    ..Edit::default()
};

// `path` is relative to the vault root. Nothing is written by the preview.
let p = vault.preview_sections("n.md", &[edit.clone()]).unwrap();
// The same edits and the token write exactly the previewed bytes; a changed note is refused with `STALE`.
vault.apply_sections("n.md", &[edit], &p.token).unwrap();
assert!(vault.read_note("n.md").unwrap().contains("new"));
```

`InsertBefore` and `InsertAfter` take whole sections as `content`, heading line included (for example `"## New\n\ntext\n"`), at the level of the neighbouring heading; blank lines at the seams are added when missing. `Vault::write_atomic` creates missing parent directories, so `"notes/plan.md"` works in a new vault. To list notes use `Vault::list_entries(directory, recursive, glob, include_dirs)`.

`Vault::open_read_only(path)` opens a vault for reading only: `preview_sections`, `read_note` and `list_entries` work, and every write, `apply_sections` included, fails with `Code::ReadOnly` and changes nothing. `Code` is an enum that implements `Debug`, `Clone`, `Copy` and `PartialEq` (`Code::as_str()` gives the `SCREAMING_SNAKE_CASE` name); its variants are `NotFound`, `Conflict`, `HashMismatch`, `Stale`, `Ambiguous`, `Overlap`, `CountMismatch`, `HeadingLevel`, `Suffix`, `Segment`, `DestNotDir`, `BatchCollision`, `MissingContent`, `InvalidHeading`, `Traversal`, `FrontmatterParse`, `TooLarge`, `Encoding`, `ReadOnly` and `Io`. `Vault::open` takes a directory (it must exist); `preview_sections` returns a `VaultPreview` (`preview`, a `preview::Preview` whose `diff` is the same line diff as above; `token`; and `appended_ledger_events`, which is `None` unless the vault has a `.analysant/` directory), and fails with a `PreviewFailure` (the per-edit errors, or one other error). `Error`, `PreviewFailure`, `Preview`, `VaultPreview` and `CommitReceipt` implement `Debug` (and `Error` implements `std::error::Error`), so `unwrap`, `{:?}` and `?` work. A token is not used up by applying it: it is refused (`STALE`) only when the note, the edits or the path no longer match what was previewed, so an apply that changed the note cannot be repeated, while one that left the note byte-for-byte unchanged can. `apply_sections` returns a `CommitReceipt`. `Vault::commit_batch` applies several operations (`Op`) to several notes all together or not at all.

## Licence

`MIT`. EditAnt is a renamed fork of [zekaizer/md-mcp](https://github.com/zekaizer/md-mcp) by Luke Lee, whose manifest
declares MIT; see `THIRD-PARTY.md` (shipped in this package) for the notice, the commit taken and what changed.
