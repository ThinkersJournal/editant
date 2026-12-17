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
