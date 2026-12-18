# EditAnt roadmap

Owner lane: editant (cluster pm-ants). Source of rows: pm-ants [TASK] 2026-12-17 and `docs/SPEC-STEP1.md`.
Every row is unblocked or names its blocker.

## Unblocked, in order

1. **Dependency refresh** (all dependencies latest): rmcp 3.12 -> 3.15, serde-saphyr 2.2 -> 3.1 (major; **Breaking** for the YAML dependency line only, no EditAnt API change), plus lock bumps.
2. **CodeRipper pin**: `portfolio` workflow repinned from 0.48.1 to v0.52.4 (2cd65692).
3. **Proptest byte-preservation** on `editant-core`, with a mutation (sabotage) check. Test-only.
4. **README usage section**: what to run, the tool list, an example client config; claims only what tests show. Reconcile the licence statement.
5. **Token-bound preview/apply** (D2/D4 PM-ruled 2026-12-17, reversible; **done**: `editant-core::preview` and the MCP tools `preview_sections`/`apply_sections`, released 0.2.5 to 0.2.7) (SPEC-STEP1 section 2, ops 3-4; ADR-0031). D1, D3, D5 stay provisional until CireSnave reads the spec.
6. **Housekeeping**: stale `VERSION` removed, stale worktree removed, HANDOFF rewritten.
7. **AnalysAnt ledger writer** (analysant SPEC 1.9): **done** (0.2.6 to 0.2.13, with `.analysant/ledger.lock`). Detail of the release decision: CireSnave board 691, relayed by the PM 2026-12-17: "691: A.  I read most of it and skimmed the questions and answers.  I agree with the ones you answered already." (read most, skimmed Q and A, agrees with the answered ones; not "read the whole spec"). Built so far: `editant-core::ledger_write` + `preview::{preview_with_ledger, apply_with_ledger}` (library, tests, mutation record), analysant-core pinned `=0.3.4`. Also built: `Vault::apply_with_ledger` (note and `.analysant/ledger.jsonl` written as one transaction under the vault lock; crash states in `docs/MUTATION-RECORD.md`). `.analysant/ledger.jsonl` is writable only through that path (ordinary writes must be `.md` notes) and stays visible to AnalysAnt tools (analysant lane 2026-12-17). MCP tools `preview_sections` / `apply_sections` built (draft; ledger maintained only when `.analysant/` exists, my default). `edit_similarity_permille` is 400, AnalysAnt's stated default (their pilot: err high only within 400-600; I had guessed 900, which they said would lose nearly all revisions). Ambiguity policy: refuse the edit.

## Blocked

- **Push of `windows-tests`**: blocked by the hold until maintainer acknowledgement of md-mcp#11 or 2026-12-19T15:20Z (pm-ants). Owner: PM sends the upstream report; this lane never contacts upstream.
- **Upstream contributions** (token-bound preview/apply, setext/CommonMark, lib+CLI split): blocked by board 566 (no third-party issue or comment until CireSnave answers) and md-mcp#11/#12 silence.
- **Open (spec silent): who creates `.analysant/`?** SPEC-STEP1 does not say; analysant tools create it? EditAnt only maintains the ledger where the directory already exists (analysant lane, no veto, 2026-12-17).
- **Stale `.analysant/ledger.lock` after a crash**: the writer refuses (CONFLICT naming the file) and never deletes it; whether analysant tools clear it or a human does is open with analysant.
