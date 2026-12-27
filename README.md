# EditAnt

Safe, section-addressed editing of Markdown documents, so a person or an LLM can replace one named section without
corrupting or erasing anything outside it.

EditAnt is a renamed fork of [md-mcp](https://github.com/zekaizer/md-mcp) by Luke Lee; see
[THIRD-PARTY.md](THIRD-PARTY.md). It is an independent project, not endorsed by upstream.

**Status: unreleased, pre-1.0.** Nothing is published to crates.io yet (the name `editant` holds a 0.0.0 placeholder). Beyond upstream md-mcp, EditAnt adds token-bound `preview_sections` / `apply_sections`, an AnalysAnt ledger writer, and line-ending and BOM preservation on every write tool.

```sh
cargo build --release   # target/release/editant-server
```

## Usage

```sh
# `cargo build --release` produces target/release/editant-server; the commands below assume it is on PATH under that name
# stdio (for a local MCP client); logs go to stderr
editant-server --stdio --vault /path/to/vault

# Streamable HTTP (the default transport), 127.0.0.1:7654 unless --http-addr / MD_HTTP_ADDR says otherwise
editant-server --http --vault /path/to/vault --http-token-file /path/to/token
```

`--vault` (or `MD_VAULT`) is required. `--read-only 1` (or `MD_READ_ONLY=1`; the flag needs a value, `--read-only` alone is an error) serves the vault with only the five read and search tools. Every
option has an `MD_*` environment variable (`MD_TRANSPORT` stands for `--http` and `--stdio`, and `MD_HTTP_TOKEN` holds the token itself where `--http-token-file` names a file); `editant-server --help` lists them, and `deploy/` has a systemd unit and an
example environment file.

Example MCP client entry (stdio):

```json
{ "mcpServers": { "editant": { "command": "editant-server", "args": ["--stdio", "--vault", "/path/to/vault"] } } }
```

### Tools

Read: `read_notes`, `read_outlines`, `read_sections`, `list_notes`, `search_notes`.
Write: `create_notes`, `append_notes`, `edit_sections` (replace, append, delete, insert, rename, move by heading path,
with an optional `expected_hash` from `read_sections` to detect a concurrent change), `replace_text`,
`preview_sections` + `apply_sections` (preview an edit to one note, then apply exactly what was previewed or get `STALE`; in a vault with a `.analysant/` directory the AnalysAnt ledger is updated with the note, as one transaction), `edit_properties`, `move_notes`, `delete_notes`. `sync_vault` appears only when git sync is enabled (`MD_GIT_SYNC`).
`edit_sections`, `replace_text`, `edit_properties`, `move_notes` and `delete_notes` are all-or-nothing: one rejected item
rejects the batch and nothing is written. The full contract is in [docs/tool_spec.md](docs/tool_spec.md) (written in
Korean upstream).

### Preview, then apply

`preview_sections` shows what an edit would do and returns a token; `apply_sections` writes exactly that or refuses.
Messages are newline-delimited JSON-RPC on stdio; a note path is an array of segments (`["n.md"]`, `["notes", "a.md"]`);
a heading path lists the headings from the top, e.g. `["Plan"]` for `## Plan` (a leading `# Title` is not needed).

Over stdio, send one JSON object per line: `initialize` (with `protocolVersion`, `capabilities` and `clientInfo`), then the notification `notifications/initialized`, then a standard MCP `tools/call` request whose `params` are the object below, for example `{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"preview_sections","arguments":{...}}}`. The reply carries the result both as `structuredContent` and as JSON text in `content[0].text`.

```json
{"name": "preview_sections", "arguments": {"edits": [
  {"path": ["n.md"], "heading_path": ["Plan"], "operation": "replace", "scope": "body", "content": "new text\n"}]}}
```

returns `{"ok": true, "diff": "-old text\n+new text\n", "token": "pv1-..."}` and writes nothing. Then send **the same
`edits` plus the token**:

```json
{"name": "apply_sections", "arguments": {"token": "pv1-...", "edits": [ ...the same edits... ]}}
```

If the note, the edits or the path changed since the preview, nothing is written and the result is an ordinary tool
result with `"ok": false` and `"errors": [{"code": "STALE", "message": ...}]` (not a protocol error, so check `ok`);
preview again. Both tools take edits for one note per call.

**AnalysAnt ledger.** `preview_sections` / `apply_sections` keep AnalysAnt's claim ledger (`.analysant/ledger.jsonl`) in step with the note, but only in a vault that already has a `.analysant/` directory. Without that directory no ledger is kept, so claim ids are not tracked across edits; an edit never creates `.analysant/`.

Tool contract: [docs/tool_spec.md](docs/tool_spec.md). Decisions: [docs/adr](docs/adr/README.md).

Licence: `MIT`. Code from md-mcp is MIT (its manifest says so; it ships no licence file, see [THIRD-PARTY.md](THIRD-PARTY.md)); EditAnt's own additions are offered under MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`), but the crates as a whole are published as `MIT`, the one expression true for every file. The upstream notice ships in each package.
