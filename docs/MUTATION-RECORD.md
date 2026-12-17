# Mutation record

Hand-run sabotage checks: break the code on purpose, run the test, confirm it fails. A test that never failed
against a break proves less than one that did. No `cargo-mutants` run exists; this file lists only what was tried.

| Date | Test (file) | Deliberate break | Result |
|---|---|---|---|
| 2026-12-17 | `replace_touches_only_its_section`, `delete_removes_only_its_section` (`crates/editant-core/tests/byte_preservation.rs`) | `patch_sections` splice range extended one byte past the span | both failed |
| 2026-12-17 | `remove_property_drops_only_its_line` (same file) | `remove_key` drained one extra line | failed |
| 2026-12-17 | `crates/editant-core/tests/preview.rs` | `apply` token comparison replaced by `true` | 2 failed |
| 2026-12-17 | same | path left out of the token | 1 failed |
| 2026-12-17 | same | original bytes left out of the token | 1 failed |
| 2026-12-17 | same | replacement bytes left out of the token | 1 failed |
| 2026-12-17 | same | an unresolvable edit swallowed (`unwrap_or_default`) | **survived; no behaviour change, argued below** |
| 2026-12-17 | `set_property_preserves_other_lines` (same file) | none tried | **unproven** |

Run on Linux, `editant-core` at the commit that added the test file. The other 345 tests were not sabotaged.

## Why the surviving `preview` mutant changes no behaviour

In `apply`, a failing `patch_sections(..)` normally returns `STALE` at once. The mutant turns the failure into an empty
`String` and carries on to compare `token_for(path, original, "")` with the token. `patch_sections` is deterministic,
and the token binds the hash of the original bytes. A token from `preview` exists only for bytes on which
`patch_sections` succeeded. So when it fails now, the current bytes differ from the previewed bytes, the hash over
`original` differs, and the comparison fails: `STALE`, the same result. The only way to reach `Ok("")` would be a token
whose previewed result was empty **and** whose original bytes are unchanged, but on unchanged bytes `patch_sections`
would not have failed. The mutant is unreachable, not merely untested. The stop condition (never return bytes other
than the previewed ones) holds with or without the early return.
