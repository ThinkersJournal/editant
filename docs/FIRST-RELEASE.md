# First-release readiness (a check, not a publish)

Asked by pm-ants, 2026-12-18, modelled on sortant's `docs/FIRST-RELEASE.md`. **Nothing is published; `publish = false` stays
on both crates until the PM lifts it.** Measured at `origin/main` 5f9fbbb..a01d0aa (0.2.10), rustc 1.100.1, Windows 11.
PASS / GAP (needs a decision or work) / NOT MEASURED. Open items are collected at the end.

| # | Item | Verdict | Evidence |
|---|---|---|---|
| 1 | Name on crates.io | PASS (placeholder ours) | `editant` exists: `0.0.0` placeholder, owner `ciresnave`, repository ThinkersJournal/editant. `editant-core` and `editant-server` do not exist (crates.io API, 2026-12-18). Which crate carries the name `editant` is a decision (see open item 1) |
| 2 | What is published | GAP (decision) | Two crates, both `publish = false`: `editant-core` (library) and `editant-server` (binary + library for tests). `editant-server` depends on `editant-core` by `path` only (`[workspace.dependencies]` has no `version`), so it cannot be published before `editant-core`, and the dependency needs `version = "..."` added |
| 3 | Crate metadata | GAP | Neither crate sets `description`, `repository`, `readme`, `keywords`, `categories`, `homepage`. Only `license`, `authors`, `edition`, `rust-version` are set (workspace) |
| 4 | Licence | GAP (decision) | Workspace declares `MIT`; `LICENSE-MIT` and `LICENSE-APACHE` both exist; README says own additions are MIT OR Apache-2.0 and upstream md-mcp's are MIT. `THIRD-PARTY.md` records the fork, commit `8fa953a`, and credit to Luke Lee. A published crate needs one SPDX expression that is true for the whole tree; no NOTICE file exists (not needed unless upstream carries one) |
| 5 | MSRV | GAP | `rust-version = "1.100"` equals the pinned toolchain `1.100.1` (rust-toolchain.toml): it is "latest", not a measured minimum, and CI tests only the pinned toolchain. Either state it as "latest stable" or measure the lowest version that builds |
| 6 | No path or git dependencies | PASS for third parties, GAP for the internal path | Third-party dependencies are all crates.io (`analysant-core =0.3.4` exact pin, rmcp 3.15, serde-saphyr 3.1, ...). Internal `editant-core` is a path dependency (item 2) |
| 7 | Dependencies at latest | PASS at 2026-12-17 (#12), re-check before publish | Refreshed in #12. `analysant-core` is deliberately pinned `=0.3.4`: its writer flow may change in any 0.n minor, re-confirm per minor. Also: `cargo` warns `unused workspace dependency insta` and `memchr` (declared in the workspace, used by no crate) |
| 8 | cargo-deny / licences / advisories | PASS in CI | `cargo-deny`, `licence-and-spdx`, CodeQL and the portfolio sweep are required checks and pass on main |
| 9 | Tests | PASS | Windows whole workspace 551 passed, 0 failed (2026-12-18, #19 branch); Linux 541 passed (WSL, 2026-12-17) plus python e2e 207/207. One timing-sensitive test was widened to a 30 s deadline (#18) |
| 10 | Library docs build (docs.rs) | GAP | `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p editant-core` fails: `public documentation for transaction links to private item Vault::recover_transactions` (`transaction.rs:7`). docs.rs does not fail on warnings, but the link would be broken. Other items: 1 error, 0 further. `editant-server` docs not measured |
| 11 | README claims compiled/run | GAP | README commands were run by a fresh agent (below) but no CI job runs them; there is no doctest for the library, and `editant-core` has no README of its own for its crate page |
| 12 | Fresh-eyes trial (EXPECTATIONS 6.24) | DONE once, redo on the final README | 2026-12-17: a Sonnet agent given only the README ran the stdio server, listed tools, previewed, applied and provoked STALE. All worked; gaps (request shapes, same edits plus token, `ok:false`, binary name) were fixed in #16. Limits: one agent, a Linux binary built from the repo (not `cargo install` from crates.io), stdio only (not HTTP/OAuth) |
| 13 | Packaging | NOT MEASURED | `cargo package` needs `publish` flipped locally and the internal dependency version (items 2-3). Not run; I will run it when those are decided |
| 14 | Yank policy | GAP (decision) | CireSnave's board 693 answer ("your yank policy is fine", 2026-12-17) is for sortant. None is recorded for editant. Proposal: same text (yank only for a build failure, a soundness bug, or a wrong result under the tool contract; each yank gets a CHANGELOG line) |
| 15 | Version / changelog | PASS | `CHANGELOG.md` per version; pm-assist stamps (0.2.x). The first published number is the PM's allocation |
| 16 | Public posture of the Windows work | HOLD | Two local commits (`windows-tests`) wait for the board 563 upstream wake (2026-12-19T15:00Z); not a publish gate by itself |
| 17 | Patent sweep | NOT MEASURED (not this lane) | Records are kept outside the repo (`C:/Projects/patent-records`); whether it gates a publish is the PM's call |

## Open items (only these)

1. **Decide the crate layout and the name `editant`:** publish `editant-core` + `editant-server` under their own names and keep
   `editant` as a placeholder, or make `editant` the server binary crate. (PM / CireSnave.)
2. **Add `version` to the internal `editant-core` dependency**, and the metadata (`description`, `repository`, `readme`,
   `keywords`, `categories`) to both crates. (Lane, after item 1.)
3. **One true SPDX expression** (item 4): MIT, or MIT OR Apache-2.0 with the fork's MIT upstream part credited. (PM / CireSnave.)
4. **MSRV**: say "latest stable" or measure a minimum. (Lane, on a decision.)
5. **Fix the one rustdoc error** and remove the unused `insta` and `memchr` workspace dependencies. (Lane, small PR; not
   opened yet: a further same-day PR needs a release from pm-assist.)
6. **Doctest or CI job that runs the README commands**, and a short README for `editant-core`. (Lane.)
7. **A final fresh-eyes trial** against the final README, including a build from the packaged crate. (Lane, last.)
8. **Yank policy for editant** (item 14). (PM / CireSnave.)
9. **`cargo package --list` and a dry run** once 1-3 are decided. (Lane.)
