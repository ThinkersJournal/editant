# EditAnt roadmap

Owner lane: editant (cluster pm-ants). Source of rows: pm-ants [TASK] 2026-12-17 and `docs/SPEC-STEP1.md`.
Every row is unblocked or names its blocker.

## Unblocked, in order

1. **Dependency refresh** (all dependencies latest): rmcp 3.12 -> 3.15, serde-saphyr 2.2 -> 3.1 (major; **Breaking** for the YAML dependency line only, no EditAnt API change), plus lock bumps.
2. **CodeRipper pin**: `portfolio` workflow repinned from 0.48.1 to v0.52.4 (2cd65692).
3. **Proptest byte-preservation** on `editant-core`, with a mutation (sabotage) check. Test-only.
4. **README usage section**: what to run, the tool list, an example client config; claims only what tests show. Reconcile the licence statement.
5. **Token-bound preview/apply design note** (SPEC-STEP1 section 2, ops 3-4) in `docs/`. D1-D5 are provisional until CireSnave reads the spec.
6. **Housekeeping**: stale `VERSION` removed, stale worktree removed, HANDOFF rewritten.

## Blocked

- **Push of `windows-tests`**: blocked by the hold until maintainer acknowledgement of md-mcp#11 or 2026-12-19T15:20Z (pm-ants). Owner: PM sends the upstream report; this lane never contacts upstream.
- **AnalysAnt ledger writer** (analysant SPEC 1.9): blocked by "no ledger writes before CireSnave reads the spec" and by pm-ants choosing the analysant-core pin (0.3.1 vs 0.3.4). Owner lane: analysant, via pm-ants.
- **Upstream contributions** (token-bound preview/apply, setext/CommonMark, lib+CLI split): blocked by board 566 (no third-party issue or comment until CireSnave answers) and md-mcp#11/#12 silence.
