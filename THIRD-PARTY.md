# Third-party code

## md-mcp

EditAnt is a renamed fork of [zekaizer/md-mcp](https://github.com/zekaizer/md-mcp) by **Luke Lee**, taken at commit
`8fa953a782c8e63fdea191fc8ac26e28214f2972`. Thank you.

### Licence and credit

At that commit upstream's `Cargo.toml` declares, in `[workspace.package]`:

```toml
license = "MIT"
authors = ["Luke Lee"]
```

Both lines date from upstream commit `9612fc747ce849bb9a6f1fc041c02f5d24da0d11` (2026-06-25). Upstream has no LICENSE file
and states no copyright line, so none is invented here. The licence it declares:

> MIT License
>
> Copyright holder not stated upstream (`Cargo.toml` gives `authors = ["Luke Lee"]`).

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

Upstream was asked for a licence file ([zekaizer/md-mcp#12](https://github.com/zekaizer/md-mcp/issues/12)) and whether it
takes pull requests ([#11](https://github.com/zekaizer/md-mcp/issues/11)). Neither had a reply after 14 days
(2026-12-04); both stay open.

`LICENSE-MIT` and `LICENSE-APACHE` in this repository cover EditAnt's own work. They do not replace the notice above for
upstream's.

### What changed

- Names: `md-core`, `md-server` and `md-mcp` became `editant-core`, `editant-server` and `editant`, in paths, code and text.
- An `SPDX-License-Identifier: MIT` line was added to the `.rs` files, and `cargo fmt` was run.
- `tests/e2e/` was updated to send ADR-0029 segment-array paths. At the commit above it still sends string paths and
  fails against upstream's own server.
- A race in one upstream unit test (`hook_receives_each_record_on_stdin`, `events.rs`) was fixed: it now waits for the
  record, not just for the output file.

### Files copied from upstream

**Unchanged** (12):

- `.gitignore`
- `docs/adr/0005-content-hash.md`
- `docs/adr/0018-git-automation.md`
- `docs/adr/0019-sync-health-and-push-retry.md`
- `docs/adr/0022-link-rewrite-on-move.md`
- `docs/adr/0023-cli-arguments-and-clap.md`
- `docs/adr/0025-insertion-placement.md`
- `docs/adr/0026-outline-addressing-and-text-encoding.md`
- `docs/adr/0027-literal-text-replacement.md`
- `docs/adr/0029-path-segments.md`
- `rust-toolchain.toml`
- `rustfmt.toml`

**Changed** (37):

- `.github/workflows/release.yml`
- `CONTEXT.md`
- `Cargo.lock`
- `Cargo.toml`
- `Makefile`
- `deploy/README.md`
- `deploy/obsidian-view.md`
- `docs/adr/0001-record-architecture-decisions.md`
- `docs/adr/0002-implementation-language-and-stack.md`
- `docs/adr/0003-document-parser-and-section-model.md`
- `docs/adr/0004-frontmatter-parse-and-typed-splice.md`
- `docs/adr/0006-vault-path-jail-and-atomic-write.md`
- `docs/adr/0007-multi-file-transaction.md`
- `docs/adr/0008-concurrency-and-isolation.md`
- `docs/adr/0009-delete-recovery-and-move-validation.md`
- `docs/adr/0010-search-strategy.md`
- `docs/adr/0011-error-envelope-and-structured-output.md`
- `docs/adr/0012-testing-and-benchmarking.md`
- `docs/adr/0013-http-transport.md`
- `docs/adr/0014-oauth-authentication.md`
- `docs/adr/0015-stdio-end-to-end-suite.md`
- `docs/adr/0016-git-sync-integration.md`
- `docs/adr/0017-event-journal-and-hook.md`
- `docs/adr/0020-deployment-and-configuration-posture.md`
- `docs/adr/0021-structured-logging.md`
- `docs/adr/0024-unified-move-primitive.md`
- `docs/adr/0028-byte-level-note-api.md`
- `docs/adr/0030-read-only-vault.md`
- `docs/adr/README.md`
- `docs/tool_spec.md`
- `tests/e2e/README.md`
- `tests/e2e/harness.py`
- `tests/e2e/run.py`
- `tests/e2e/suites/__init__.py`
- `tests/e2e/suites/functional.py`
- `tests/e2e/suites/fuzz.py`
- `tests/e2e/suites/hardening.py`

**Renamed (upstream path in brackets) and changed** (41):

- `crates/editant-core/Cargo.toml` [`crates/md-core/Cargo.toml`]
- `crates/editant-core/benches/core_benches.rs` [`crates/md-core/benches/core_benches.rs`]
- `crates/editant-core/src/document.rs` [`crates/md-core/src/document.rs`]
- `crates/editant-core/src/error.rs` [`crates/md-core/src/error.rs`]
- `crates/editant-core/src/frontmatter.rs` [`crates/md-core/src/frontmatter.rs`]
- `crates/editant-core/src/lib.rs` [`crates/md-core/src/lib.rs`]
- `crates/editant-core/src/links.rs` [`crates/md-core/src/links.rs`]
- `crates/editant-core/src/listing.rs` [`crates/md-core/src/listing.rs`]
- `crates/editant-core/src/patch.rs` [`crates/md-core/src/patch.rs`]
- `crates/editant-core/src/path.rs` [`crates/md-core/src/path.rs`]
- `crates/editant-core/src/relink.rs` [`crates/md-core/src/relink.rs`]
- `crates/editant-core/src/replace.rs` [`crates/md-core/src/replace.rs`]
- `crates/editant-core/src/section.rs` [`crates/md-core/src/section.rs`]
- `crates/editant-core/src/text.rs` [`crates/md-core/src/text.rs`]
- `crates/editant-core/src/transaction.rs` [`crates/md-core/src/transaction.rs`]
- `crates/editant-core/src/vault.rs` [`crates/md-core/src/vault.rs`]
- `crates/editant-server/Cargo.toml` [`crates/md-server/Cargo.toml`]
- `crates/editant-server/src/api.rs` [`crates/md-server/src/api.rs`]
- `crates/editant-server/src/cjk_fold.rs` [`crates/md-server/src/cjk_fold.rs`]
- `crates/editant-server/src/config.rs` [`crates/md-server/src/config.rs`]
- `crates/editant-server/src/envelope.rs` [`crates/md-server/src/envelope.rs`]
- `crates/editant-server/src/events.rs` [`crates/md-server/src/events.rs`]
- `crates/editant-server/src/http.rs` [`crates/md-server/src/http.rs`]
- `crates/editant-server/src/lib.rs` [`crates/md-server/src/lib.rs`]
- `crates/editant-server/src/main.rs` [`crates/md-server/src/main.rs`]
- `crates/editant-server/src/oauth.rs` [`crates/md-server/src/oauth.rs`]
- `crates/editant-server/src/sync.rs` [`crates/md-server/src/sync.rs`]
- `crates/editant-server/src/tools_organize.rs` [`crates/md-server/src/tools_organize.rs`]
- `crates/editant-server/src/tools_read.rs` [`crates/md-server/src/tools_read.rs`]
- `crates/editant-server/src/tools_search.rs` [`crates/md-server/src/tools_search.rs`]
- `crates/editant-server/src/tools_sync.rs` [`crates/md-server/src/tools_sync.rs`]
- `crates/editant-server/src/tools_transfer.rs` [`crates/md-server/src/tools_transfer.rs`]
- `crates/editant-server/src/tools_write.rs` [`crates/md-server/src/tools_write.rs`]
- `crates/editant-server/src/vault_path.rs` [`crates/md-server/src/vault_path.rs`]
- `crates/editant-server/tests/api.rs` [`crates/md-server/tests/api.rs`]
- `crates/editant-server/tests/e2e.rs` [`crates/md-server/tests/e2e.rs`]
- `crates/editant-server/tests/http.rs` [`crates/md-server/tests/http.rs`]
- `crates/editant-server/tests/oauth.rs` [`crates/md-server/tests/oauth.rs`]
- `deploy/editant.env.example` [`deploy/md-mcp.env.example`]
- `deploy/editant.service` [`deploy/md-mcp.service`]
- `deploy/editantctl` [`deploy/mdctl`]

**Replaced by EditAnt's own text** (1):

- `README.md`
