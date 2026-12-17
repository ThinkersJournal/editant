# Mutation record

Hand-run sabotage checks: break the code on purpose, run the test, confirm it fails. A test that never failed
against a break proves less than one that did. No `cargo-mutants` run exists; this file lists only what was tried.

| Date | Test (file) | Deliberate break | Result |
|---|---|---|---|
| 2026-12-17 | `replace_touches_only_its_section`, `delete_removes_only_its_section` (`crates/editant-core/tests/byte_preservation.rs`) | `patch_sections` splice range extended one byte past the span | both failed |
| 2026-12-17 | `remove_property_drops_only_its_line` (same file) | `remove_key` drained one extra line | failed |
| 2026-12-17 | `preview::tests` (`crates/editant-core/src/preview.rs`) | `apply` token comparison replaced by `true` | 2 failed |
| 2026-12-17 | same | path left out of the token | 1 failed |
| 2026-12-17 | same | original bytes left out of the token | 1 failed |
| 2026-12-17 | same | replacement bytes left out of the token | 1 failed |
| 2026-12-17 | same | an unresolvable edit swallowed (`unwrap_or_default`) | **survived, equivalent**: the empty result still hashes differently from the token, so `apply` still returns `STALE`; no behaviour changed |
| 2026-12-17 | `set_property_preserves_other_lines` (same file) | none tried | **unproven** |

Run on Linux, `editant-core` at the commit that added the test file. The other 345 tests were not sabotaged.
