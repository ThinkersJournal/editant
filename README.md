# EditAnt

Safe, section-addressed editing of Markdown documents, so a person or an LLM can replace one named section without
corrupting or erasing anything outside it.

EditAnt is a renamed fork of [md-mcp](https://github.com/zekaizer/md-mcp) by Luke Lee; see
[THIRD-PARTY.md](THIRD-PARTY.md). It is an independent project, not endorsed by upstream.

**Status: freshly forked and unreleased.** None of EditAnt's planned additions exist yet. The crate name `editant`
is reserved on crates.io at 0.0.0.

```sh
cargo build --release   # target/release/editant-server
```

Tool contract: [docs/tool_spec.md](docs/tool_spec.md). Decisions: [docs/adr](docs/adr/README.md).

Licence: code from md-mcp is MIT; EditAnt's own additions are MIT OR Apache-2.0.
