# First-release readiness (a check, not a publish)

Asked by pm-ants, 2026-12-18, modelled on sortant's `docs/FIRST-RELEASE.md`. **Nothing is published; `publish = false` stays
on both crates until the PM lifts it.** Measured at `origin/main` 5f9fbbb..a01d0aa (0.2.10), rustc 1.100.1, Windows 11.
PASS / GAP (needs a decision or work) / NOT MEASURED. Open items are collected at the end.

| # | Item | Verdict | Evidence |
|---|---|---|---|
| 1 | Name on crates.io | PASS, decision pending (board 696) | `editant` exists: `0.0.0` placeholder, owner `ciresnave`, repository ThinkersJournal/editant. `editant-core` and `editant-server` do not exist (crates.io API, 2026-12-18). PM recommends A: `editant-core` is the library, `editant-server` the program; both are prepared as if A and nothing is named publicly until CireSnave answers |
| 2 | What is published | PASS (prepared) | Two crates, both still `publish = false` (the PM lifts it). `editant-server` now depends on `editant-core` with `version = "0.2"` plus the path (`^0.2` covers every 0.2.x; a 0.3 release must edit it, cargo refuses otherwise). `editant-core` first |
| 3 | Crate metadata | FIXED | `description`, `repository`, `readme`, `keywords`, `categories` on both crates (`homepage`/`documentation` left unset: the repository is the homepage, docs.rs the documentation) |
| 4 | Licence | FIXED, see "Licence provenance" below | `MIT`, the upstream notice kept and shipped in both packages (`THIRD-PARTY.md`, `LICENSE-MIT`, `LICENSE-APACHE` copied into each crate directory; a test fails if a copy drifts) |
| 5 | MSRV | FIXED, measured | `rust-version = "1.89"`. Measured on Windows at a01d0aa: `cargo +1.89 test --workspace --ignore-rust-version` passes entirely (core lib 253, byte_preservation 6, ledger_write 10, preview 8, server lib 211, api 32, e2e 2, http 20, oauth 3). On 1.88 the locked `uuid 1.29.3` fails to compile (`eq_ignore_ascii_case` not const), and `serde-saphyr 3.1.0` and `uuid` declare 1.89, so the floor is the dependencies', not EditAnt's. CI job `msrv (1.89)` keeps it true; the pinned development toolchain (1.100.1) is separate |
| 6 | No path or git dependencies | PASS | Third-party dependencies are all crates.io (`analysant-core =0.3.4` exact pin, rmcp 3.15, serde-saphyr 3.1, ...). The internal dependency carries a version (item 2) |
| 7 | Dependencies at latest | PASS at 2026-12-17 (#12); re-check before publish | `analysant-core` is deliberately pinned `=0.3.4` (its writer flow may change in any 0.n minor, re-confirm per minor). The unused workspace dependencies `insta` and `memchr` are removed (cargo warned about both) |
| 8 | cargo-deny / licences / advisories | PASS in CI | `cargo-deny`, `licence-and-spdx`, CodeQL and the portfolio sweep pass on main |
| 9 | Tests | PASS | Windows whole workspace 551 passed, 0 failed (2026-12-18, #19 branch); Linux 541 passed (WSL, 2026-12-17) plus python e2e 207/207 |
| 10 | Library docs build (docs.rs) | FIXED | `RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps --workspace` failed with 4 links to private items (1 in `editant-core`, 3 in `editant-server`); now clean (Finished, 2026-12-18). CI job `rustdoc-and-package-list` keeps it clean |
| 11 | README claims checked | FIXED | `crates/editant-core/README.md` is a doctest (preview, apply, STALE) and the crate page; `crates/editant-server/tests/readme.rs` fails if the README's tool lists and the server's `tools/list` differ, or if a flag it shows is missing from `--help` |
| 12 | Fresh-eyes trial (EXPECTATIONS 6.24) | DONE once, redo on the final README | 2026-12-17: a Sonnet agent given only the README ran the stdio server, listed tools, previewed, applied and provoked STALE. Gaps (request shapes, same edits plus token, `ok:false`, binary name) fixed in #16. Limits: one agent, a Linux binary built from the repo (not `cargo install` from crates.io), stdio only (not HTTP/OAuth) |
| 13 | Packaging | MEASURED: `cargo package --list` for both | `editant-server`: 30 files incl. `LICENSE-MIT`, `LICENSE-APACHE`, `THIRD-PARTY.md`, `README.md`. `editant-core`: 23 files incl. the same four. The CI job `rustdoc-and-package-list` fails if a licence file or the notice goes missing. A full `cargo package` (verify build) needs `editant-core` on crates.io first, so it is the PM's publish order |
| 14 | Yank policy | RULED BY THE PM, pending CireSnave's objection | Copied from sortant's final text (CireSnave: "your yank policy is fine", board 693, PM relay 2026-12-17, which was about sortant, not editant): a version is yanked only for a build failure, a soundness bug, or a wrong result under the tool contract (`docs/tool_spec.md`); never for style, MSRV or docs; every yank gets a CHANGELOG line and a fixed release; no yank without the PM's word (yanks stay CireSnave's through the PM) |
| 15 | Version / changelog | PASS | `CHANGELOG.md` per version; pm-assist stamps (0.2.x). The first published number is the PM's allocation |
| 16 | Public posture of the Windows work | HOLD | Two local commits (`windows-tests`) wait for the board 563 upstream wake (2026-12-19T15:00Z); not a publish gate by itself |
| 17 | Patent sweep | NOT MEASURED (not this lane) | Records are kept outside the repo; whether it gates a publish is the PM's call |

## Licence provenance (pm-ants task, "I am not a plageurist")

Read-only, no contact with upstream. Upstream `zekaizer/md-mcp` at `HEAD` (pushed 2026-11-25), tree of 106 entries:

- **No licence file and no notice file**: 0 entries match `licen|notice|copying` (control: the same query lists `Cargo.toml`, `crates/md-core/Cargo.toml`, `crates/md-server/Cargo.toml`, so the filter works). The GitHub licence field is empty.
- **The manifest declares `license = "MIT"` and `authors = ["Luke Lee"]`** (`Cargo.toml` lines 9-10). That is all upstream states: no copyright line, no licence text. This is unclear in the strict sense (a declaration, no grant text), as `THIRD-PARTY.md` already records; we asked in md-mcp#12 and have had no reply, and we do not contact upstream (board 566).
- **Our copy, file by file** (counts from `THIRD-PARTY.md`, taken at upstream `8fa953a`): 91 upstream paths: 12 unchanged, 37 changed in place, 41 renamed and changed, 1 replaced by our own text (`README.md`). 42 `.rs` files carry an SPDX line (41 `MIT`, 1 `MIT OR Apache-2.0`).
- **The true SPDX expression for what we have is `MIT`.** Upstream's part is declared MIT only, so nothing licenses it as Apache-2.0; `MIT OR Apache-2.0` for the whole would offer a licence we cannot grant for upstream's files. Our own additions may be taken under either (`LICENSE-APACHE` stays, per file SPDX lines say which), but a crate has one expression and it must hold for every file. The upstream notice (`THIRD-PARTY.md`, with Luke Lee's credit, the commit and what changed) ships in both packages, and `LICENSE-MIT` carries our own copyright line. Nothing here drops the upstream notice.
- **Open for the PM / CireSnave:** if upstream answers with a real licence file, `THIRD-PARTY.md` and the copyright line are updated from it. Until then the declared `MIT` is what we can say.

## Open items (only these)

1. **Name** (board 696, CireSnave): which crate carries `editant`. Prepared as if A; nothing public until answered. (PM.)
2. **A final fresh-eyes trial** against the final README, including a build from the packaged crate: after the publish order is known. (Lane.)
3. **A real licence file from upstream**, if it ever answers (md-mcp#12): update `THIRD-PARTY.md`. (Held: board 566.)
4. **Full `cargo package` verify build**: possible only after `editant-core` is on crates.io. (PM publish order.)
5. **Patent sweep** gating (item 17). (PM.)
