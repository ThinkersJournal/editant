# Changelog

## 0.4.8 - 2026-12-28 (allocated by pm-assist; tests and docs, not breaking)

- Tests for the core batch, trash-path, move rollback and heading-path behaviour, and for the server's all-or-nothing tools, line endings, logging and README links; README says which environment variable stands for the transport flags and the token file. No behaviour change.

## 0.4.7 - 2026-12-27 (allocated by pm-assist; tests only)

- Tests: the environment flags, seconds values, journal and hook, git layers and introduction note of the server configuration; the log format and transport variables read from the environment (checked on a child process); redeeming an authorization code, the code, ticket and token lifetimes, the client table and the authorize check of the OAuth module; list and search paging at the exact page size, the query cap and `frontmatter_exists`.

## 0.4.6 - 2026-12-26 (allocated by pm-assist; tests and dependency updates, not breaking)

- Tests: the ledger writer and the preview token have inline tests (the ledger paths, the 400 permille default, an unparsable ledger is a `CONFLICT` naming the ledger, the first claim is one event and a repeat adds none, the token depends on every part and cannot confuse where one part ends); `VaultPath::is_root` has a test; `--read-only` without a value is refused; `edit_sections` refuses a wrong `expected_hash` with `HASH_MISMATCH` and takes the hash read from the section.
- Tests: batch size and content budget limits in the response envelope, the `.md` prefix rule of `confined_note`, the event timestamp and the ten-mebibyte journal rotation, the token lifetimes, base URL, clock, redirect-scheme check, HTML escaping and authorize form of the OAuth module, and the documented defaults of a list and a search request.
- Dependencies: `rmcp` 3.17.0 and `thiserror` 2.0.24.

## 0.4.5 - 2026-12-24 (allocated by pm-assist; docs and tests, not breaking)

- Documentation: every public item of `editant` and `editant-server` has a doc comment, and both crates deny `missing_docs`; the tool specification and the root README show a `STALE` refusal as `{"ok": false, "errors": [{"code": "STALE", ...}]}`; the `editant` README says that insert content carries its heading, that `write_atomic` creates parent directories, and names `Vault::list_entries`. Tests: five more for `links.rs` and one for `replace.rs`, with the mutation record updated (`docs/MUTATION-RECORD.md`).

## 0.4.4 - 2026-12-23 (allocated by pm-assist; tests, docs and release prep, not breaking)

- Tests and docs: seven property tests for path handling (`crates/editant/tests/path_properties.rs`); eight new tests for `patch.rs` from a `cargo-mutants` run; `docs/fresh-eyes-trial.md` describes the post-publish README trial. A read-only vault previews but does not apply (`crates/editant/tests/read_only.rs`). The lockfile is refreshed (tokio 1.55.0 and five other packages). `cargo-mutants` runs on seven more core files, with new tests for the survivors (`docs/MUTATION-RECORD.md`).

## 0.4.3 - 2026-12-21 (allocated by pm-assist; docs only, not breaking)

- Documentation: the `editant` README shows writing through a vault (`Vault::preview_sections` and `apply_sections`, with a second doctest) and says what the token binds, which `Edit` fields each operation needs, the error types, and that mixed line endings are refused with `ENCODING`.

## 0.4.2 - 2026-12-20 (allocated by pm-assist; tests and docs, not breaking)

- Reading a directory as a note answers `NOT_FOUND` on Windows, as it does on Unix. Tests and docs: `cargo-mutants` runs on `path.rs` and `vault.rs`, with new tests for the survivors.

## 0.4.1 - 2026-12-19 (allocated by pm-assist; CI and docs, not breaking)

- CI also runs the test suite on `windows-latest`. Documentation: UPGRADING covers 0.3.0 and 0.4.0, and the version notes in `Cargo.toml`, FIRST-RELEASE, MUTATION-RECORD and ROADMAP match the current state; ROADMAP row 8 (read-back after write) is declined, to be reopened only on an observed mismatch or a request.

## 0.4.0 - 2026-12-19 (allocated by pm-assist; breaking: newly refused input)

- Breaking: note operations refuse the protected directories (`.git`, `.editant`) under any spelling the filesystem accepts (another case, an NTFS stream suffix, trailing dots or spaces, a Windows 8.3 short name) and refuse any path that reaches one through a symlink, with `TRAVERSAL`. A symlink to an ordinary directory keeps working.
- The test suite passes on Windows (the shell-hook test runs on Unix only; the git conflict test sets `core.autocrlf` to false).

## 0.3.0 - 2026-12-19 (allocated by pm-assist; the library crate editant-core is renamed editant, breaking)

- Breaking (not yet released to crates.io): the library crate `editant-core` is renamed `editant` (Rust path `editant_core` becomes `editant`, directory `crates/editant`); the program crate stays `editant-server`. Update `editant-core = ...` in a Cargo.toml to `editant = ...`.

## 0.2.16 - 2026-12-18 (allocated by pm-assist; fix and tests, not breaking)

- `set_property` / `remove_property` (and so `edit_properties`): keys written with an escape or quotes (`"a\tb"`, a BOM, `'it''s'`) or with a leading dash (`-a`) are found by both. A key the scanner cannot locate (an explicit `? key` entry) is refused with `FRONTMATTER_PARSE`, naming the key and saying nothing was changed.

## 0.2.15 - 2026-12-18 (allocated by pm-assist; tests and docs only, not breaking)

- Tests and docs only: first mutation run on `frontmatter.rs` (87 mutants; nine new tests for `set_property`/`remove_property` kill 9 of the 19 survivors, the `verify_set`/`verify_remove` guards among them; the other 10 are argued in `docs/MUTATION-RECORD.md`); the `editant-core` README gains notes from a fresh-eyes trial against the packaged crate.

## 0.2.14 - 2026-12-18 (allocated by pm-assist; docs, dependency and test changes, not breaking)

- Docs only: `docs/tool_spec.md` describes `preview_sections` / `apply_sections`; README status line corrected; UPGRADING covers 0.2.3 to 0.2.13; ROADMAP rows 5 and the ledger writer marked done.
- Dependencies: rmcp 3.15 to 3.16 (no EditAnt API change). CI: `portfolio` workflow repinned to CodeRipper main 28e8dec6 (was v0.52.4).
- Tests: first cargo-mutants run on the ledger writer, preview/apply and the endings policy (68 mutants, 6 survivors in `text.rs`, killed by new tests); recorded in `docs/MUTATION-RECORD.md`.

## 0.2.13 - 2026-12-18 (allocated by pm-assist; AnalysAnt ledger lock, not breaking)

- `apply_sections` in an AnalysAnt project now creates `.analysant/ledger.lock` exclusively (after the vault lock) for the whole read, merge and write, and removes it last, as the AnalysAnt ledger-writer rule requires. If the file exists it refuses at once with `CONFLICT` naming the file; a lock left by a crashed writer is never removed automatically. `Vault::ledger_lock` is new. `commit_batch` now refuses a write to the ledger path (`CONFLICT`): only `apply_sections` writes it, under the lock.

## 0.2.12 - 2026-12-18 (allocated by pm-assist; first-release preparation, no behaviour change, not breaking)

- First-release preparation, no behaviour change: package metadata and a README for both crates; `editant-server` names `editant-core` by version as well as path; `rust-version` is 1.89, measured (CI job `msrv (1.89)`); rustdoc builds without warnings (CI job `rustdoc-and-package-list`); the licence files and the upstream notice ship in each crate; unused workspace dependencies `insta` and `memchr` removed; the README is checked by tests (`editant-core` doctest, `editant-server/tests/readme.rs`). The licence stays `MIT` (see `docs/FIRST-RELEASE.md`).

## 0.2.11 - 2026-12-18 (allocated by pm-assist; byte-preservation fix, not breaking)

- `append_notes` no longer rewrites the note it appends to: the existing bytes (CRLF, BOM) stay as they are and the appended text takes the note's line ending. `create_notes` keeps the CRLF/BOM of the content it is given, also around the frontmatter block it adds. Both refuse mixed line endings with `ENCODING`. `editant_core::text::uses_crlf` is new.

## 0.2.10 - 2026-12-18 (allocated by pm-assist; byte-preservation fix, not breaking)

- `edit_sections`, `replace_text` and `edit_properties` now keep a note's CRLF line endings and BOM (only the edited text changes) and refuse a note with mixed endings (code `ENCODING`), like `apply_sections`. `restore_eol` and `refuse_mixed_endings` are public in `editant_core::text`.

## 0.2.9 - 2026-12-18 (allocated by pm-assist; Windows fixes, not breaking)

- Windows path handling corrected; the commit hook now runs on Windows (through `cmd /C`); the whole test suite passes on Windows.

## 0.2.8 - 2026-12-17 (allocated by pm-assist; additive, not breaking)

- `apply` / `apply_sections` keep the note's CRLF line endings and BOM: only the edited text changes (a note with mixed endings is refused by preview and apply with an ENCODING error, so no byte outside the edit changes). The token still hashes the LF-normalised note. `editant-core` lib tests now compile on Windows (unix-only symlink/permission tests are `cfg(unix)`).
- Docs and tests only: README (a fresh-eyes trial by a Sonnet agent given only the README; its gaps are fixed: request shapes, same edits plus token, STALE as `ok:false`), tool descriptions and ADR-0031 say that without a `.analysant/` directory no ledger is kept and claim ids are not tracked across edits; ROADMAP records that who creates `.analysant/` is open; more tests (one-note rule) and a mutation run on the MCP tools and transaction recovery (`docs/MUTATION-RECORD.md`, incl. line-ending behaviour).

## 0.2.7 - 2026-12-17 (allocated by pm-assist; additive MCP tools, not breaking)

- `Vault::apply_with_ledger` (0.2.6, library, nothing published) is renamed `Vault::apply_sections` and keeps the ledger only in a vault with a `.analysant/` directory; `Vault::preview_sections` added.
- MCP tools `preview_sections` and `apply_sections` (apply refuses with STALE unless the note, ledger, edit and path are exactly as previewed; the ledger is maintained only in a vault that has a `.analysant/` directory). New dependency `analysant-core` pinned `=0.3.4`. Similarity threshold 400 permille (AnalysAnt's stated default); ambiguous claim matches refuse the edit.

## 0.2.6 - 2026-12-17 (allocated by pm-assist; additive library API, not breaking)

- `editant-core::ledger_write` and `preview::{preview_with_ledger, apply_with_ledger}`: the AnalysAnt ledger events a note edit implies, bound with the note into one token, and `Vault::apply_with_ledger`, which writes the note and `.analysant/ledger.jsonl` as one transaction  (library only; no MCP tool yet).

## 0.2.5 - 2026-12-17 (allocated by pm-assist; additive library API, not breaking)

- `editant-core::preview`: token-bound `preview` / `apply` for section edits (ADR-0031), and a `STALE` error code. Library only; no MCP tool exposes it yet.
- README trial (built and run over stdio): corrected `--read-only` (it needs a value: `--read-only 1`) and said where the binary is.
- Docs: `UPGRADING.md`, `examples/`, `docs/MUTATION-RECORD.md`; ROADMAP updated.

## 0.2.4 - 2026-12-17 (allocated by pm-assist; dependency update, no API change; not breaking)

- Dependencies to latest: rmcp 3.15, serde-saphyr 3.1 (major line of the YAML crate; no EditAnt API change), lockfile refreshed (tokio, tracing, memchr, getrandom and others).
- CI: `portfolio` workflow repinned to CodeRipper v0.52.4 (2cd65692).
- Removed the stale `VERSION` file (read by nothing; the workspace version is in `Cargo.toml`).
- Added `ROADMAP.md`.
- Docs: ADR-0031, a proposal for token-bound preview/apply (not implemented; waits on SPEC D2/D4).
- README: usage, tool list, example client entry.
- Tests: proptest byte-preservation properties for section edits and frontmatter set/remove in `editant-core`, with a recorded sabotage check.

## 0.2.3 - 2026-12-17 (allocated by pm-assist)

- CI: the `deny` job runs cargo-deny from the checksummed release binary of CodeRipper's composite action (no Docker Hub pull).

## 0.2.2 - 2026-12-08 (allocated by pm-assist)

- `serde_json` 1.0.157 in the lockfile (RUSTSEC-2026-0649, RUSTSEC-2026-0650).

## 0.2.1 - 2026-12-07 (allocated by pm-assist)

- Docs only: SPEC step 1 D7 status now reflects the md-mcp fork (#5).

## 0.2.0 - 2026-12-06 (allocated by pm-assist; **Breaking**)

- **Breaking:** minimum Rust version raised from 1.95 to 1.100; toolchain pinned to 1.100.1.
- `HANDOFF.md` is no longer tracked.

## 0.1.1 - 2026-12-05 (allocated by pm-assist)

- rmcp 3 ignores unparsable stdio input. EditAnt keeps answering it with JSON-RPC "Parse error" (-32700, null id), so stdio behaviour is unchanged.
- Dependencies to latest stable: rmcp 3.12, serde-saphyr 2.2 (no longer an exact pin), getrandom 0.4, sha2 0.11, base64 0.23, lockfile refreshed.
- CI: cargo-deny (`deny.toml`), actions pinned to commit SHAs (checkout v7.0.1).
- release.yml: the release tag name is passed to the script as data, not interpolated into it.

## 0.1.0 - 2026-12-04

- Import of zekaizer/md-mcp at `8fa953a` (Luke Lee's work; see THIRD-PARTY.md), renamed to `editant-core` / `editant-server`. Breaking against 0.0.x (first product code). Nothing is published.

## 0.0.3 - 2026-11-26

- CI only: portfolio workflow pinned to coderipper 467fd259 (0.48.1), editant#4. No code change; not breaking. Allocated by pm-assist.

## 0.0.2 - 2026-11-22

- docs: SPEC section 8 re-confirmed against analysant-core 0.3.0 (docs only).

## 0.0.1 - 2026-11-21

- Docs and CI only; no product code.
- SPEC-STEP1: survey, decisions D1-D7 (build on zekaizer/md-mcp), section 1.3 fit verdict, section 8 AnalysAnt ledger-writer interface.
- CI skeleton: licence files, SPDX check, CodeRipper portfolio sweep.
- LICENSE-APACHE replaced with the canonical Apache-2.0 text.
