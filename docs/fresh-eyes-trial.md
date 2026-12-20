# Fresh-eyes trial: how to run it

Run once `editant` and `editant-server` are on crates.io, and again after any README change.

1. Start a fresh agent on Sonnet with no repository access, only a temporary empty directory and network access to crates.io.
2. Give it exactly this task and nothing else: "Using only the published `editant` crate page and its README, build a small Rust program that opens a temporary vault, writes a note, previews an edit, applies it with the token, then repeats the apply against the changed note and shows the refusal. Then install `editant-server` and use it over stdio to list tools, preview and apply one edit. Report every point where you had to guess."
3. Pass when: both parts build and run first time from the README alone, the stale apply is refused, and the report names no guess about a request shape, a token format, an error code or a binary name.
4. Record the date, the two versions and each guess in `docs/FIRST-RELEASE.md` row 12; fix each guess in the README and run again.
