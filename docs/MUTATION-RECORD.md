# Mutation record

Hand-run sabotage checks: break the code on purpose, run the test, confirm it fails. A test that never failed
against a break proves less than one that did. Later sections record `cargo-mutants` runs on a few files; the rest of the code has not had one (see ROADMAP).

| Date | Test (file) | Deliberate break | Result |
|---|---|---|---|
| 2026-12-17 | `replace_touches_only_its_section`, `delete_removes_only_its_section` (`crates/editant/tests/byte_preservation.rs`) | `patch_sections` splice range extended one byte past the span | both failed |
| 2026-12-17 | `remove_property_drops_only_its_line` (same file) | `remove_key` drained one extra line | failed |
| 2026-12-17 | `crates/editant/tests/preview.rs` | `apply` token comparison replaced by `true` | 2 failed |
| 2026-12-17 | same | path left out of the token | 1 failed |
| 2026-12-17 | same | original bytes left out of the token | 1 failed |
| 2026-12-17 | same | replacement bytes left out of the token | 1 failed |
| 2026-12-17 | same | an unresolvable edit swallowed (`unwrap_or_default`) | **survived; no behaviour change, argued below** |
| 2026-12-17 | `crates/editant/tests/ledger_write.rs` | new ledger events dropped from the merge | 5 failed |
| 2026-12-17 | same | ambiguity refusal removed | 1 failed |
| 2026-12-17 | same | `apply_with_ledger` token comparison removed | 1 failed |
| 2026-12-17 | same | unparsable ledger swallowed (`unwrap_or_default`) | 1 failed |
| 2026-12-17 | same | similarity threshold set to 0 | 1 failed (after adding `an_unrelated_rewrite_is_gone_plus_minted_never_a_revision`; it survived before) |
| 2026-12-17 | same | note-before left out of `ledger_token` | 1 failed (`a_different_note_that_yields_the_same_result_is_still_stale`, added for this; survived before) |
| 2026-12-17 | same | ledger-before left out of `ledger_token` | 1 failed (`a_different_ledger_text_that_yields_the_same_result_is_still_stale`, added for this) |
| 2026-12-17 | same | ledger-after left out of `ledger_token` | **survived; cannot be killed, argued below** |
| 2026-12-17 | `transaction::tests::with_ledger` (`crates/editant/src/transaction.rs`) | simulated failure/crash between and after the two writes | see "Crash states" below |
| 2026-12-17 | `tools_write::tests` (`crates/editant-server/src/tools_write.rs`) | `apply_sections` handler passes an empty token | 2 failed |
| 2026-12-17 | same | one-note-per-call check removed | survived first (the second edit failed on a missing heading, which still gave an error at index 1); test changed so both notes have the heading; now 1 failed |
| 2026-12-17 | same | `preview_sections` returns no token | 4 failed |
| 2026-12-17 | same | `preview_sections` returns no diff | 1 failed |
| 2026-12-17 | same | `apply_sections` reports `ok` on an error | 3 failed |
| 2026-12-17 | `transaction::tests` (`crates/editant/src/transaction.rs`) | recovery ignores the committed flag (always rolls back) | 2 failed (`recovery_leaves_a_committed_journal_applied`, `a_crash_after_the_commit_flag_keeps_the_committed_pair`) |
| 2026-12-17 | same | recovery does not clear a committed journal's leftovers | 2 failed (same two) |
| 2026-12-17 | same | `ledger_enabled` always false | 4 failed |
| 2026-12-17 | same | plain (no-ledger) apply skips the token check | 2 failed |
| 2026-12-17 | `crates/editant/tests/preview.rs` | `preview` hashes the raw (CRLF) note instead of the LF-normalised one | 1 failed (`crlf_and_lf_sources_share_a_token_and_a_result`) |
| 2026-12-17 | `set_property_preserves_other_lines` (same file) | none tried | **see "cargo-mutants on frontmatter.rs" below (2026-12-18)** |

Run on Linux, `editant` at the commit that added the test file. The other 345 tests were not sabotaged.

## Why the surviving `preview` mutant changes no behaviour

In `apply`, a failing `patch_sections(..)` normally returns `STALE` at once. The mutant turns the failure into an empty
`String` and carries on to compare `token_for(path, original, "")` with the token. `patch_sections` is deterministic,
and the token binds the hash of the original bytes. A token from `preview` exists only for bytes on which
`patch_sections` succeeded. So when it fails now, the current bytes differ from the previewed bytes, the hash over
`original` differs, and the comparison fails: `STALE`, the same result. The only way to reach `Ok("")` would be a token
whose previewed result was empty **and** whose original bytes are unchanged, but on unchanged bytes `patch_sections`
would not have failed. The mutant is unreachable, not merely untested. The stop condition (never return bytes other
than the previewed ones) holds with or without the early return.

## Why leaving ledger-after out of the ledger token cannot change the written bytes

The code path: `apply_with_ledger` computes `update = propose(path, &replacement, ledger_text)` and then compares
`ledger_token(path, original, replacement, ledger_text, &update.ledger)` with the token. `update.ledger` is returned
to the caller only when that comparison succeeds, and it is a pure, deterministic function of `(path, replacement,
ledger_text)`. All three of those inputs are already in the token (`path`, `after` = `replacement`, `lbefore` =
`ledger_text`). So two calls that agree on the other four token parts have the same `update.ledger`; leaving it out
cannot make the comparison succeed in a case where it would otherwise fail, and the returned ledger bytes are
whatever `propose` gives for inputs the token already pins. The only way to make it matter is a non-deterministic
`propose`, which the whole-suite determinism tests (`an_unchanged_note_appends_nothing`, the preview/apply equality
checks) would expose. It stays in the token as a cheap integrity check of `propose` itself, not because a test needs it.

(The earlier "before" survivors were killed, not argued: the two `..._still_stale` tests fail when the note-before or
ledger-before part is dropped, because they give `apply` a different note or ledger that yields the same result and
expect `STALE`. That is a policy, not a necessity: any byte difference since the preview refuses.)

## Crash states (note + ledger transaction)

All run on Linux (`transaction.rs` unit tests do not compile on Windows on `main`).

| Situation | State left on disk | After the next `Vault::open` |
|---|---|---|
| ledger path unreadable (a directory squats there) | note and ledger exactly as before, no journal | n/a (refused before any write; a second-write failure after a first success is the engine rollback, covered by `a_failing_op_rolls_back_earlier_ops`) |
| crash after the note write, before the ledger write | **new note, no ledger, journal pending** | note back to the old bytes, still no ledger, journal gone |
| crash after both writes, before the commit flag | new note and new ledger, journal pending | both restored to their previous bytes, journal gone |
| crash after the commit flag, before the journal is cleared | new note and new ledger, journal pending **marked committed** | recovery only clears the leftovers; the committed pair stays (`a_crash_after_the_commit_flag_keeps_the_committed_pair`) |
| note or ledger changed after the preview | nothing written; `STALE` | n/a |

So the one half-written state (new note without its ledger) exists only between the crash and the next open, which
runs recovery before anything else.

## Line endings and the token

`preview`, `apply` and the ledger variants first LF-normalise the note (`normalize_newlines`), then patch and hash.
So a CRLF note and the same note with LF give **the same token and the same result**, and `apply` writes the
LF-normalised note. The ledger text is **not** normalised for the token: the ledger is always written LF, and a ledger file
someone re-saved with CRLF is stale against a token taken on the LF one (the safe direction). Tested by
`crlf_and_lf_sources_share_a_token_and_a_result` (killed by the "hashes raw bytes" mutant above).

Update: `apply` now restores CRLF (and a BOM) on the result when the note was uniformly CRLF, so bytes outside the edit are identical (`bytes_outside_the_edit_are_identical_on_a_crlf_note_with_a_bom`); a note with mixed endings is refused by preview and apply (code ENCODING, test `a_note_with_mixed_endings_is_refused_by_preview_and_apply_and_nothing_is_changed`); proptest `apply_changes_only_the_edited_section_on_lf_crlf_and_bom_notes` covers LF, CRLF and BOM. `edit_sections` and the other tools still write LF.


## cargo-mutants on the ledger writer, preview/apply and the endings policy (2026-12-18, Windows)

`cargo mutants -p editant --jobs 1 --timeout 120` over `ledger_write.rs`, `preview.rs` and `text.rs`, own target
directory, at the tree after 0.2.13. First run: 68 mutants, **58 caught, 4 unviable, 6 missed, 0 timeouts**. All six
survivors were in `text.rs`: `Span::len` (`-` to `+`, hidden because the only test used a span starting at 0),
`uses_crlf` (all three return-value replacements, no test of its own), and two in `restore_eol` (`&&` to `||`, `>` to
`>=` on the CRLF count). Tests added: `a_span_away_from_zero_has_its_own_length`,
`uses_crlf_tells_crlf_lf_and_no_break_apart`, `restore_eol_converts_only_uniform_crlf_notes_and_keeps_the_bom`.
Second run over `text.rs` (43 mutants): 42 caught, 1 missed: `text.rs:95` `crlf > 0` to `crlf >= 0` in `restore_eol`. I first
read it as equivalent and was wrong: for a source with no line break the original keeps LF, the mutant would turn
newlines in the edited text into CRLF. Killed by `restore_eol_leaves_a_note_without_line_breaks_in_lf`. Re-run on `restore_eol` (9 mutants): 9 caught.


## cargo-mutants on `frontmatter.rs` (`set_property`, `remove_property`; 2026-12-18, Windows)

`cargo mutants -p editant --jobs 1 --timeout 120 --file crates/editant/src/frontmatter.rs`, own target
directory, at 0.2.14. First run: 87 mutants, **64 caught, 19 missed, 3 timeouts, 1 unviable**. New tests (all in the
module's `tests`): `with_frontmatter_writes_exactly_one_newline_after_the_yaml`,
`setting_one_key_keeps_the_other_lines_and_the_blank_line_before_the_next_key`,
`a_flush_left_list_belongs_to_its_key_and_goes_with_it`, `a_blank_line_inside_a_list_value_does_not_end_the_value`,
`a_nested_key_with_the_same_name_is_not_the_top_level_key`, `a_quoted_key_matches_only_its_own_name`,
`a_key_followed_by_a_key_with_a_block_value_does_not_swallow_it`,
`broken_yaml_is_refused_by_set_and_remove_with_a_parse_error`,
`broken_yaml_is_refused_even_when_the_key_to_remove_is_absent`. After them 19 missed became 12 (10 in `key_extent`/`next_nonblank_is_continuation`, 2 verify guards); the 10 come from re-running
`key_extent`, `validate_block`, `inner_text` and `next_nonblank_is_continuation` (38 mutants: 25 caught, 3 timeouts
(`+=` in the `key_extent` loop: an endless loop, counted as caught by the timeout), **10 missed**; with the two verify guards (not in that re-run, missed in the full run) that is 12. By site:

| Site | Why it survives | Status |
|---|---|---|
| `text`-level `inner_text:114` `+` to `*` | killed by the new tests | killed |
| `key_extent:259:92` `end + 1` to `end - 1` / `end * 1` in `&lines[end + 1..]` | the slice is only searched for its first non-blank line; `end * 1` starts at the blank line itself (skipped), `end - 1` starts one line earlier | **no observable difference found; argued, not proven** |
| `key_extent:266` `>`, `+`, `267` `-=` (the trailing-blank trim loop) | a blank line is only counted into the extent when the next non-blank line is a continuation, which is counted too, so the extent never ends on a blank and the loop body never runs | **unreachable by construction** (defensive code; deleting it would be the honest fix, not done here) |
| `274` `next_nonblank_is_continuation -> true` | same: the extra blank lines it admits are removed again by the trim loop | **equivalent given the trim loop** (the two survivors are one fact) |
| `299` `verify_set`, `315` `verify_remove` -> `Ok(())` | **killed** by `a_value_continued_on_unindented_lines_is_refused_by_set_and_remove_not_written_broken` and `setting_a_key_the_scanner_cannot_recognise_is_refused_not_written_twice` (re-run over these functions: 5 mutants, 5 caught) | killed |

`set_property` itself is now proven by the tests above on: exact output for a plain key, a list value, a flush-left
list, a blank line inside and after a value, nested and quoted keys, and refusal of broken YAML.

### The guards, and the corpus run against them (pm-ants TASK 2026-12-18)

A corpus run (35 keys, 32 values, set on an absent and an existing key, remove) covered inputs the line scanner and
the guards must handle; each is held by a guard before anything is written:

- a value continued on **unindented** lines (`a: [1,` then `2]`, or a quoted scalar over two lines): `verify_set` /
  `verify_remove` refuse (`FrontmatterParse`) an edit that would leave broken YAML;
- a key whose written form is escaped or odd (`"a\tb"`, a BOM, a newline, a leading `-` as in `-a`): the scanner finds
  the existing key, and `verify_set` refuses an edit that would leave a duplicate key.

Both are pinned by tests that fail if the guard is removed. The scanner reads such keys (below), and `set_property` and `remove_property` refuse a key they cannot locate with `FRONTMATTER_PARSE`, naming it.

### Frontmatter keys: what the scanner reads, and the writer audit

Behaviour: `is_top_level_key` reads a quoted key the way YAML does (closing quote found with escapes, then un-escaped) and
treats only `-` followed by whitespace as a list item; `set_property` / `remove_property` refuse, with
`FRONTMATTER_PARSE` naming the key and saying nothing was changed, a key that is in the parsed map but has no line they
can match (an explicit `? key`); `remove_property` refuses in the same way. Tests that pin it:
`keys_written_escaped_quoted_or_with_a_leading_dash_are_found_by_set_and_remove`,
`a_list_item_is_not_mistaken_for_a_key_that_starts_with_a_dash`,
`an_explicit_question_mark_key_is_refused_by_set_and_remove`.
Mutants on the changed lines (`--in-diff`, 29 mutants): 26 caught, 1 unviable, 2 missed (`||` to `&&` in the list-item
test of `is_top_level_key`); a test for a flush-left `- x: 1` / `-<tab>x: 1` item killed them, and a re-run over
`is_top_level_key` shows 16 of 16 caught.

Writer audit (read, not run): every frontmatter write (`set_property`, `remove_property`) re-parses its own result
(`verify_set`, `verify_remove`). The other writers do not read the file back after the write: `Vault::write_resolved`
writes a temp file, `fsync`s it and renames it over the target, and returns `Err` on any I/O error (`transaction.rs`
`apply_op` then journals and rolls back on a failed op); section edits (`patch_sections`) rely on the byte-preservation
proptests and the all-or-nothing batch, `replace_text` on its match-count check (`COUNT_MISMATCH`), `append_notes` and
`create_notes` on the text they were given. I found no other writer without such a check; the
class of risk that is left is "the write succeeded but the bytes are not the intended ones", which only a read-back would
catch and none of those writers does.

## cargo-mutants on `path.rs` and `vault.rs` (2026-12-19, Windows, main b36822c, one job)

- `path.rs`: 10 mutants, 10 caught.
- `vault.rs`: 97 mutants, 76 caught, 7 unviable, 14 missed. Eight new tests (and one Windows-only test) pin the misses: `is_read_only`, the link checks (`links_into_protected`: a path through no link, a linked `.git` protects only its target, a chain of exactly 40 links resolves and 41 do not), the short-name shapes, `remove_empty_dir` (removes an empty directory, spares a protected one and the root), `read_note` of a missing note or a directory, `ledger_lock` failing for a reason other than "exists", and a note that cannot be opened. Re-run over the affected functions: 56 mutants, 51 caught, 1 unviable, 4 missed; the survivor in `read_note` (the new `is_dir` guard) has the Windows-only test, which has not been re-run against that mutant yet.
- One behaviour change came out of it: reading a directory as a note answers `NOT_FOUND` on Windows as it does on Unix (it was `IO` there).
- Left, argued and not proven: `fsync_parent` (best effort, `let _ =` discards the result, so no test can see it) and the `"."` arm of `follow_links` (`resolve_rel` drops `.` components and link targets skip `CurDir`, so the arm is not reached).

## cargo-mutants on the rest of the core library (2026-12-21 to 2026-12-23, Windows, one job)

Each run started from a detached worktree at a committed SHA with its own target directory. "Caught" means a test failed; "timeout" means the test run hit the limit (the limit and the unmutated baseline are given where they differ).

| File | SHA | Mutants | Caught | Unviable | Timeout | Missed |
|---|---|---|---|---|---|---|
| `patch.rs` | 87fb72e | 160 | 143 | 3 | 3 | 11 |
| `patch.rs` rerun (eight new tests) | 55d4379 | 100 | 90 | 1 | 3 | 6 |
| `patch.rs` rerun (three more tests) | 6cf77dd | 79 | 75 | 1 | 0 | 3 |
| `patch.rs` `blank_run_start` | 13bbfe0 | 17 | 16 | 0 | 0 | 1 |
| `section.rs` | 87fb72e | 5 | 4 | 1 | 0 | 0 |
| `document.rs` | 87fb72e | 113 | 94 | 9 | 0 | 10 |
| `document.rs` rerun (six new tests) | e80e261 | 56 | 52 | 3 | 0 | 1 |
| `replace.rs` | 3fb4533 | 52 | 46 | 2 | 0 | 4 |
| `replace.rs` rerun | 037e690 | 33 | 29 | 2 | 0 | 2 |
| `relink.rs` | 3fb4533 | 55 | 47 | 2 | 1 | 5 |
| `relink.rs` rerun | 037e690 | 37 | 33 | 1 | 2 | 1 |
| `listing.rs` | 3fb4533 | 91 | 80 | 1 | 0 | 10 |
| `listing.rs` rerun | 037e690 | 82 | 80 | 0 | 0 | 2 |
| `links.rs` | 3fb4533 | 332 | 198 | 51 | 39 | 44 |
| `links.rs` rerun (14 new tests, limit 120 s) | 553f7c2 | 194 | 136 | 22 | 26 | 10 |

Baselines (unmutated test run): 5 to 13 s. The three `patch.rs` timeouts (`blank_run_end` line 366, `append_pos` line 430 twice) were rerun at a 900 s limit against a 5 s baseline and still time out: they are hangs, not caught by an assertion. The other timeouts (`relink.rs`, `links.rs`) are `+=` mutants of a loop counter that make the loop stand still or run backwards; they ran at limits of 30 to 120 s against a 6 s baseline and are probable hangs, not confirmed at a longer limit.

New tests after each run are in the matching test module (`patch.rs`, `document.rs`, `replace.rs`, `relink.rs`, `listing.rs`, `links.rs`). The last round of tests (a destination followed by spaces before `)`, a label with an escaped and a bare bracket, an empty label on a later line, escapes in angled and bare destinations, a file against a directory of the same name, years before year one, replacement hits with more lines after them) was mutation-tested at 0248c5f, over the functions it touches, one job, limit 120 s:

| File and functions | Mutants | Caught | Unviable | Timeout | Missed |
|---|---|---|---|---|---|
| `replace.rs` `replace_text`, `detect_overlaps` | 20 | 17 | 2 | 0 | 1 |
| `relink.rs` `relative_dest` | 6 | 6 | 0 | 0 | 0 |
| `listing.rs` `iso8601_utc` and the rest of the file's listed functions | 77 | 77 | 0 | 0 | 0 |
| `links.rs` `parse_inline_at`, `parse_refdef`, `parse_dest` | 140 | 106 | 22 | 9 | 3 |

The misses are `replace.rs` 109:64 (`-` to `+`, the line-delta sign in `replace_text`), and `links.rs` 184:22 (`>` to `>=`) and 267:23 (`+` to `-` and to `*`). 184:22 is killed by `a_title_needs_whitespace_before_it`, and the `+` to `-` mutant of 267:23 by `a_destination_may_start_on_the_line_after_the_opening_parenthesis`; each test fails with the mutation applied by hand and passes without it (not rerun under `cargo-mutants`). The `+` to `*` mutant of 267:23 starts the scan at the `<` itself, which the scan treats as an ordinary byte: argued equivalent below (reasoned, not proven). The 9 `links.rs` timeouts are loop-counter mutants at a 120 s limit against a 6 s baseline: probable hangs, unconfirmed. `replace.rs` 109:64 was a real survivor; the test `a_long_match_replaced_by_a_short_one_shifts_the_next_hit_by_the_difference` fails with the mutation applied by hand and passes without it (not rerun under `cargo-mutants`).

Survivors argued equivalent (reasoned, not proven):

- `patch.rs` 530:21 and `replace.rs` 174:21 (`i + 1` to `i * 1` in the overlap loop): the pair `j == i` is skipped by the same-edit check that follows.
- `patch.rs` 375:15 (`pos > start` to `pos >= start` in `blank_run_start`): it only runs when the span holds a non-blank line, so `pos` cannot reach `start`.
- `document.rs` 394:17 (`trailing > 0` to `>= 0` in `parse_atx`): with no trailing `#` the branch returns the already-trimmed text unchanged.
- `links.rs` 96:21 and 96:70 (guard in `scan_inline`): a `!` followed by an unmasked `[` that is itself masked cannot occur, because masks start at a backtick or at the label's own `[`.
- `links.rs` 267:23 `+` to `*` (`j = k * 1` in the angled branch of `parse_dest`): the scan then begins at the `<`, which falls in the default arm and advances one byte, so the result is the same.

## cargo-mutants on the server crate (2026-12-24 to 2026-12-25, Windows, main 89b1121, one job, limit 180 s)

Each file was run from a detached worktree at 89b1121 with its own target directory (`cargo mutants -p editant-server --file ...`, `--jobs 1 --timeout 180`). Baseline: 113 s build plus 68 s test for the batch of 14 files; 194 s build plus 106 s test for `vault_path.rs`. 870 mutants were listed over 16 files; `tools_write.rs` (103 listed) was still running when this table was written, with 76 counted (37 caught, 10 missed, 29 unviable, 0 timeouts), so its row is not final.

| File | Listed | Caught | Missed | Unviable | Timeout |
|---|---|---|---|---|---|
| `vault_path.rs` | 7 | 6 | 1 | 0 | 0 |
| `tools_transfer.rs` | 19 | 14 | 1 | 4 | 0 |
| `stdio.rs` | 19 | 9 | 3 | 4 | 3 |
| `tools_sync.rs` | 25 | 8 | 10 | 7 | 0 |
| `events.rs` | 31 | 14 | 7 | 10 | 0 |
| `envelope.rs` | 33 | 24 | 6 | 3 | 0 |
| `config.rs` | 38 | 17 | 16 | 5 | 0 |
| `cjk_fold.rs` | 44 | 40 | 2 | 1 | 1 |
| `tools_read.rs` | 45 | 26 | 4 | 15 | 0 |
| `api.rs` | 52 | 44 | 4 | 4 | 0 |
| `sync.rs` | 54 | 36 | 8 | 10 | 0 |
| `http.rs` | 66 | 30 | 18 | 17 | 1 |
| `tools_organize.rs` | 93 | 77 | 2 | 14 | 0 |
| `tools_search.rs` | 95 | 67 | 15 | 13 | 0 |
| `oauth.rs` | 146 | 86 | 41 | 19 | 0 |
| `tools_write.rs` | 103 | 54 | 17 | 32 | 0 |

`tools_write.rs` final: 54 + 17 + 32 + 0 = 103. The 17 survivors are the `edit_outcome` Rename and Replace/Append/Delete arms (403, 425), `truncate_hit` `-=` (556, two), and the `MAX_WRITE_BYTES` size checks (661, 687, 805, 960, 1030, 1130, 1274: guard to `false`, `>` to `==` or `>=`). None is argued equivalent; they are open, and their tests are not written yet.

The 5 timeouts (`stdio.rs` 3, `cjk_fold.rs` 1, `http.rs` 1) are probable hangs, unconfirmed until a rerun at a longer limit.

Tests written for the survivors, committed after the run (the later commits: tests above; not rerun under `cargo-mutants`): `VaultPath::is_root` (`only_the_empty_path_is_the_vault_root`, shown failing with the body replaced by `false` and passing without it); `confined_note` in `tools_transfer.rs` (`only_a_prefix_ending_in_md_names_a_note`, committed, not yet built); `envelope.rs` boundary tests and `events.rs` tests for the record time and the rotation size (committed, not yet built). `envelope.rs` 59:16 (`len > 0` to `len >= 0`) is argued equivalent (reasoned, not proven): a zero-length item never pushes the running total past the budget.

### Tests for server survivors, shown red by hand (2026-12-27, Windows)

Each break was made by hand, the named test was run and failed, and the file was restored byte for byte. These runs are not `cargo mutants` runs: the server files have not been rerun under it since these tests.

| Test (file) | Deliberate break | Result |
|---|---|---|
| `edit_sections_with_one_bad_item_changes_no_note` (`crates/editant-server/src/tools_write.rs`) | `edit_sections` commits the good writes before answering with errors | failed |
| `a_long_hit_line_is_cut_on_a_char_boundary_and_marked` (same file) | `truncate_hit`: `end -= 1` to `end += 1` | failed. The other survivor at that line (`/=`) was not broken by hand |
| `every_write_takes_a_note_at_the_size_limit_and_refuses_one_byte_more` (same file) | `> MAX_WRITE_BYTES` to `>=`, at each of the 7 sites in turn | failed each time. The `==` and guard-to-`false` survivors at these sites were not broken by hand |
| `the_hash_an_edit_returns_is_accepted_by_the_next_edit_of_that_section` (same file) | `edit_outcome`: the `Rename` arm, then the `Replace`, `Append` and `Delete` arm, never matches | failed both times |
| `hook_receives_each_record_on_stdin` (`crates/editant-server/src/events.rs`, now run on every platform) | the hook is never run | failed |
| `a_failing_hook_is_logged_and_a_successful_one_is_not` (same file) | `run_hook_once`: the `status.success()` guard to `false`, then to `true` | failed both times |
| `section_found_returns_content_and_hash` (`crates/editant-server/src/tools_read.rs`) | `ScopeArg::as_str`: `"body"` to `""`, then `"section"` to `"xyzzy"` | failed both times |
| `outline_of_a_missing_note_reports_exists_false_and_no_error` (same file) | `read_one_outline`: the `NotFound` guard never matches | failed |
| `a_put_never_replaces_a_note_it_cannot_read` (`crates/editant-server/tests/api.rs`) | `put_note`: any read error counts as "no such note" | failed (the `PUT` answered 201) |
| `a_tag_missing_its_opening_quote_is_malformed_not_stale` (same file) | `if_match_check`: `starts_with && ends_with` to `\|\|` | failed |
| `each_core_error_maps_to_its_http_status` (`crates/editant-server/src/api.rs`) | `core_status`: the `Conflict` arm, then the `ReadOnly` arm, never matches | failed both times |
| `has_cjk_is_false_for_text_without_cjk` (`crates/editant-server/src/cjk_fold.rs`) | `has_cjk` always `true` | failed |
| `the_mcp_surface_applies_the_configured_hosts_and_origins` (`crates/editant-server/src/http.rs`) | `router`: the hosts guard, then the origins guard, always matches | failed both times |
| `the_oauth_routes_accept_only_an_allowed_host` (same file) | `host_guard`: the allowlist guard always matches, then `==` to `!=` | failed both times |
| `serve_runs_until_stopped_and_fails_on_a_taken_address` (same file) | `serve` returns at once; `!` deleted before `is_loopback`; `shutdown_signal` returns at once | failed each time |
| `the_access_log_names_the_call_of_a_body_within_the_sniff_bound` (same file) | `ACCESS_SNIFF_MAX` `*` to `+` and to `/`; the size guard to `true`, to `false`, `<=` to `>` | failed each time |
| `a_logged_body_reports_its_inner_body_and_an_abandoned_one_logs_aborted` (same file) | `AccessMeta::emit` does nothing; `is_end_stream` returns `false`; `size_hint` returns the default; the `aborted` line is dropped | failed each time |
| `ahead_count_counts_commits_not_yet_pushed` (`crates/editant-server/src/tools_sync.rs`) | `ahead_count` answers at least 1 | failed |
| `a_sync_is_logged_only_when_something_moved` (same file) | `run_sync`: `pulled > 0 \|\| pushed > 0` with `&&`, and with each `>` as `==`, `<` and `>=` | failed each time |
| `a_rejected_push_is_retried_once_and_reports_the_second_failure` (same file) | the `attempt == 0` guard to `true`, to `false`, and `==` to `!=` | failed each time |
| `auto_push_reports_the_conflict_its_fallback_sync_hits`, `auto_push_falls_back_to_a_full_sync_without_reporting_a_conflict` (same file) | `auto_push_task`: the `conflict` guard to `false`, then to `true` | failed both times |
| `auto_push_waits_out_its_backoff_and_doubles_it` (same file) | `auto_push_task`: `now() + backoff` to `-`; `backoff * 2` to `/` | failed both times |
| `a_background_sync_is_logged_for_a_conflict_and_for_a_failure_only` (`crates/editant-server/src/sync.rs`) | `log_background_sync` does nothing; its guard to `true`; `==` to `!=` | failed each time |
| `a_line_of_exactly_the_limit_is_still_checked` (`crates/editant-server/src/stdio.rs`) | `relay_input`: `>` to `>=` and to `==` | failed both times |

The survivor "delete field `found`" in `read_one_section` has no test: the line repeated the value `..base` already gives, and it was removed.

`cjk_fold.rs` 88 (`i < s.len()` to `<=` in `fold`) is argued equivalent (reasoned, not proven): at `i == s.len()` there is no next character, so the loop breaks at once.

`http.rs` 63 and 72 (the `is_empty` guard never matches in `router`) are equivalent: both breaks were made by hand and every `http::` test passed. rmcp 3.17.0 (`transport/streamable_http_server/tower.rs`) allows every host when its list is empty, and skips the origin check for an empty list unless `validate_empty_origin_allowlist` is set, which this server does not set.

`stdio.rs` 17 (`64 * 1024` to `64 + 1024`, the size of the in-process pipe) is argued equivalent (reasoned, not proven): a smaller pipe only makes the writer wait more often.

## cargo-mutants on three core files (2026-12-27, Windows, main 264074a, one job, limit 180 s)

Each file was run as its own ticket from a detached worktree at 264074a (main, not the head of any open pull request; the later change on main, #33, touches none of these files), with its own target directory: `cargo mutants -p editant --file <file> --jobs 1 --timeout 180`. The counts listed by `--list` per file (6, 57, 43) add to 106, and the three runs tested 106.

| File | Listed | Caught | Missed | Unviable | Timeout | Baseline (build + test) |
|---|---|---|---|---|---|---|
| `error.rs` | 6 | 2 | 0 | 4 | 0 | 135 s + 21 s |
| `transaction.rs` | 57 | 36 | 11 | 10 | 0 | 95 s + 14 s |
| `text.rs` | 43 | 43 | 0 | 0 | 0 | 271 s + 34 s |

No mutant timed out, so there is no timeout to confirm.

The 11 survivors in `transaction.rs`, all open (none is argued equivalent, no test is written yet):

- `new_batch_id` replaced by an empty string or a fixed string (line 120, two).
- `commit_batch` line 199, `&&` to `||`.
- `planned_trash_path` replaced by an empty string or a fixed string (line 593, two).
- `unique_trash_path`, `!` deleted (lines 598 and 603).
- `remove_path`, the `m.is_dir()` guard replaced by `false` (line 609).
- `rollback` `ReverseMove` step: `&&` to `||` (636, 638) and the `!` deleted (636).

### `transaction.rs` after the survivor tests (2026-12-27, Windows, `lane/txn-1227` at 22801ec, one job, limit 180 s)

Rerun from a detached worktree at 22801ec, with its own target directory, `--file crates/editant/src/transaction.rs --jobs 1 --timeout 180`. This is the head of the branch, not main.

| File | Listed | Caught | Missed | Unviable | Timeout | Baseline (build + test) |
|---|---|---|---|---|---|---|
| `transaction.rs` | 57 | 46 | 0 | 10 | 1 | 90 s + 8 s |

Ten of the 11 earlier survivors are caught, each shown failing against its break by a named new test. The one timeout is `unique_trash_path` line 603, `!` deleted: the lookup then loops forever, so the test run does not end. That is a probable hang, unconfirmed, and was not rerun at a longer limit; the hand break also ended only at an outer timeout, so it is not shown failing by name.

The unmutated package tests were run three times at 22801ec under a 180 s limit with the command the mutation run itself used for its baseline (`cargo test --package=editant@0.4.7`, the whole package: 356 library tests, the integration tests and 2 doc tests): all passed each time, failed 0, finished in 15 s, 7 s and 6 s of wall time, none hung. A 180 s limit is 12 to 25 times that, so this mutant counts as detected by timeout (it loops forever); the line is "timeout, detected by hang", no test names it.
