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

In `apply`, `patch_sections(..)` failing normally returns `STALE` at once. The mutant turns that failure into an
empty `String` and carries on to `token_for(path, original, "")`. A token made by `preview` always hashes a
**non-empty** result: `preview` returns `Ok` only when `patch_sections` returned `Ok`, and every `Ok` result of
`patch_sections` on these inputs is a note body that `token_for` length-prefixes (an empty result hashes as eight
zero length bytes, which a preview of a non-empty note never produced). So the comparison fails and `apply` returns the
same `STALE`. The one input where this would differ is a preview whose real result was the empty string; the token
for that is `token_for(path, original, "")`, and the mutant would then return `Ok("")`, which is exactly the
previewed bytes (empty), so it still never returns bytes other than the previewed ones. No test distinguishes the
two, and none needs to: the stop condition holds either way. A direct test (delete the only section of a note, preview,
then apply after the heading vanishes) would pin the code path if a reviewer wants it.
