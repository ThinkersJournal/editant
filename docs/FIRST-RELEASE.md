# First-release readiness (a check, not a publish)

Asked by pm-ants, 2026-12-18, modelled on sortant's `docs/FIRST-RELEASE.md`. **Nothing is published yet; `publish = false` is lifted on both crates
and the publish itself is the maintainers' step.** Measured at `origin/main` 5f9fbbb..a01d0aa (0.2.10; the later state is in the rows below and the changelog), rustc 1.100.1, Windows 11.
PASS / GAP (needs a decision or work) / NOT MEASURED. Open items are collected at the end.

| # | Item | Verdict | Evidence |
|---|---|---|---|
| 1 | Name on crates.io | PASS, decided | `editant` exists: `0.0.0` placeholder, owner `ciresnave`, repository ThinkersJournal/editant; `editant-server` does not exist (crates.io API, 2026-12-18). Decided 2026-12-18: the library takes the plain name `editant` (the placeholder already holds it) and the program is `editant-server`; the library was renamed from `editant-core` before any release. Nothing is published or tagged yet |
| 2 | What is published | PASS (prepared) | Two crates, `publish = false` lifted (the maintainers publish). `editant-server` now depends on `editant` with `version = "0.2"` plus the path (`^0.2` covers every 0.2.x; a 0.3 release must edit it, cargo refuses otherwise). `editant` first |
| 3 | Crate metadata | FIXED | `description`, `repository`, `readme`, `keywords`, `categories` on both crates (`homepage`/`documentation` left unset: the repository is the homepage, docs.rs the documentation) |
| 4 | Licence | FIXED, see "Licence provenance" below | `MIT`, the upstream notice kept and shipped in both packages (`THIRD-PARTY.md`, `LICENSE-MIT`, `LICENSE-APACHE` copied into each crate directory; a test fails if a copy drifts) |
| 5 | MSRV | FIXED, measured | `rust-version = "1.89"`. Measured on Windows at a01d0aa: `cargo +1.89 test --workspace --ignore-rust-version` passes entirely (core lib 253, byte_preservation 6, ledger_write 10, preview 8, server lib 211, api 32, e2e 2, http 20, oauth 3). On 1.88 the locked `uuid 1.29.3` fails to compile (`eq_ignore_ascii_case` not const), and `serde-saphyr 3.1.0` and `uuid` declare 1.89, so the floor is the dependencies', not EditAnt's. CI job `msrv (1.89)` keeps it true; the pinned development toolchain (1.100.1) is separate |
| 6 | No path or git dependencies | PASS | Third-party dependencies are all crates.io (`analysant-core =0.3.4` exact pin, rmcp 3.15, serde-saphyr 3.1, ...). The internal dependency carries a version (item 2) |
| 7 | Dependencies at latest | PASS at 2026-12-17 (#12); re-check before publish | `analysant-core` is deliberately pinned `=0.3.4` (its writer flow may change in any 0.n minor, re-confirm per minor). The unused workspace dependencies `insta` and `memchr` are removed (cargo warned about both) |
| 8 | cargo-deny / licences / advisories | PASS in CI | `cargo-deny`, `licence-and-spdx`, CodeQL and the portfolio sweep pass on main |
| 9 | Tests | PASS | Windows whole workspace 551 passed, 0 failed (2026-12-18, #19 branch); Linux 541 passed (WSL, 2026-12-17) plus python e2e 207/207 |
| 10 | Library docs build (docs.rs) | FIXED | `RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps --workspace` failed with 4 links to private items (1 in `editant`, 3 in `editant-server`); now clean (Finished, 2026-12-18). CI job `rustdoc-and-package-list` keeps it clean |
| 11 | README claims checked | FIXED | `crates/editant/README.md` is a doctest (preview, apply, STALE) and the crate page; `crates/editant-server/tests/readme.rs` fails if the README's tool lists and the server's `tools/list` differ, or if a flag it shows is missing from `--help` |
| 12 | Fresh-eyes trial (EXPECTATIONS 6.24) | DONE twice (second on 0.4.2, README only, packaged crate as a path dependency: built and ran first try; gaps in `Vault` usage, error types, the token and the edit fields fixed in the README, with a second doctest); redo once after the publish order | 2026-12-17: a Sonnet agent given only the README ran the stdio server, listed tools, previewed, applied and provoked STALE. Gaps (request shapes, same edits plus token, `ok:false`, binary name) fixed in #16. Limits: one agent, a Linux binary built from the repo (not `cargo install` from crates.io), stdio only (not HTTP/OAuth) |
| 13 | Packaging | MEASURED: `cargo package --list` for both | `editant-server`: 30 files incl. `LICENSE-MIT`, `LICENSE-APACHE`, `THIRD-PARTY.md`, `README.md`. `editant`: 23 files incl. the same four. The CI job `rustdoc-and-package-list` fails if a licence file or the notice goes missing. A full `cargo package` (verify build) needs `editant` on crates.io first, so it is the PM's publish order |
| 14 | Yank policy | RULED by the PM, pending the owner's objection (policy copied from sortant) | A version is yanked only for a build failure, a soundness bug, or a wrong result under the tool contract (`docs/tool_spec.md`); never for style, MSRV or docs; every yank gets a CHANGELOG line and a fixed release; no yank without the maintainers' word |
| 15 | Version / changelog | PASS | `CHANGELOG.md` per version; pm-assist stamps (0.2.x). The first published number is the PM's allocation |
| 16 | Public posture of the Windows work | HOLD | Two local commits (`windows-tests`) wait for the upstream wake (2026-12-19T15:00Z); not a publish gate by itself |

## Licence provenance (pm-ants task, "I am not a plageurist")

Read-only, no contact with upstream. Upstream `zekaizer/md-mcp` at `HEAD` (pushed 2026-11-25), tree of 106 entries:

- **No licence file and no notice file**: 0 entries match `licen|notice|copying` (control: the same query lists `Cargo.toml`, `crates/md-core/Cargo.toml`, `crates/md-server/Cargo.toml`, so the filter works). The GitHub licence field is empty.
- **The manifest declares `license = "MIT"` and `authors = ["Luke Lee"]`** (`Cargo.toml` lines 9-10). That is all upstream states: no copyright line, no licence text. This is unclear in the strict sense (a declaration, no grant text), as `THIRD-PARTY.md` already records; we asked in md-mcp#12 and have had no reply, and we do not contact upstream.
- **Our copy, file by file** (counts from `THIRD-PARTY.md`, taken at upstream `8fa953a`): 91 upstream paths: 12 unchanged, 37 changed in place, 41 renamed and changed, 1 replaced by our own text (`README.md`). 42 `.rs` files carry an SPDX line (41 `MIT`, 1 `MIT OR Apache-2.0`).
- **The true SPDX expression for what we have is `MIT`.** Upstream's part is declared MIT only, so nothing licenses it as Apache-2.0; `MIT OR Apache-2.0` for the whole would offer a licence we cannot grant for upstream's files. Our own additions may be taken under either (`LICENSE-APACHE` stays, per file SPDX lines say which), but a crate has one expression and it must hold for every file. The upstream notice (`THIRD-PARTY.md`, with Luke Lee's credit, the commit and what changed) ships in both packages, and `LICENSE-MIT` carries our own copyright line. Nothing here drops the upstream notice.
- **Open for the maintainers:** if upstream answers with a real licence file, `THIRD-PARTY.md` and the copyright line are updated from it. Until then the declared `MIT` is what we can say.

## Open items (only these)

1. **Name**: decided 2026-12-18: the library is `editant`, the program `editant-server` (row 1). Nothing is published.
2. **A final fresh-eyes trial** against the final README, including a build from the packaged crate: after the publish order is known. (Lane.)
3. **A real licence file from upstream**, if it ever answers (md-mcp#12): update `THIRD-PARTY.md`. (Held.)
4. **Full `cargo package` verify build**: possible only after `editant` is on crates.io. (publish order.)
