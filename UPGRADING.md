# Upgrading

EditAnt is unreleased and publishes nothing yet; this records what a person building from source needs to change.
Versions and dates are from [CHANGELOG.md](CHANGELOG.md).

## 0.1.x to 0.2.0 (Breaking)

- **Rust 1.100 or newer** (was 1.95). `rust-toolchain.toml` pins 1.100.1, so `rustup` picks it up by itself.
- `HANDOFF.md` is no longer tracked in the repository.

## 0.0.x to 0.1.0 (Breaking)

- First product code: the md-mcp import renamed to `editant-core` and `editant-server`. The binary is
  `editant-server`; the server reports itself as `editant`.

## 0.2.0 to 0.2.3

No action. Changes are dependency, lockfile and CI only.

## 0.2.3 to 0.2.13

No action for a person building from source; every change is additive or a bug fix. Behaviour that differs from before:

- **0.2.5 to 0.2.7**: new tools `preview_sections` and `apply_sections`; new dependency `analysant-core` (pinned). Nothing to change in existing calls.
- **0.2.8, 0.2.10, 0.2.11**: write tools now keep a note's CRLF line endings and BOM; a note with *mixed* line endings is refused with `ENCODING` instead of being rewritten. If a vault has mixed-ending notes, normalise them once.
- **0.2.9**: Windows path handling corrected; whole test suite passes on Windows.
- **0.2.12**: package metadata and `rust-version = "1.89"` (measured); no code change.
- **0.2.13**: in a vault with `.analysant/`, `apply_sections` refuses with `CONFLICT` if `.analysant/ledger.lock` exists (another writer, or one left by a crash: remove it once no writer runs). `commit_batch` refuses writes to the ledger path.
