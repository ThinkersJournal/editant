# 31. Token-bound preview and apply for `edit_sections`

## Status

**Core module built; server tools not yet.** D2 and D4 were **PM-ruled 2026-12-17 as the defaults below, reversible** (not a CireSnave ruling; CireSnave has not read SPEC-STEP1):

- **D2:** a preview/apply replaces the section body only; changing the heading stays `rename`.
- **D4:** no clock expiry. The token is bound to a hash of the previewed bytes; `apply` refuses a stale token with `STALE` and says so.

`editant_core::preview` (`preview` / `apply`, pure, no file I/O) implements this; `apply` returns the recomputed result only after its hash matched the token, so it cannot return bytes other than the previewed ones. The MCP tools `preview_sections` / `apply_sections` exist (single note per call; apply re-sends the edits and refuses with `STALE`); in a vault with a `.analysant/` directory they also bind and write the AnalysAnt ledger (`Vault::preview_sections` / `apply_sections`, one transaction). **Decision, mine, reversible:** a vault without `.analysant/` never gets a ledger created by an edit (analysant lane: no veto; consequence: without the directory claim ids are not tracked across edits; who creates the directory is open). This is differentiator (i) of SPEC-STEP1 section 1.2.

## Context

`edit_sections` already refuses a stale edit: an optional per-section `expected_hash` (blake3 of the LF-normalised
section content, [ADR-0005](0005-content-hash.md)) rejects with `HASH_MISMATCH` when the section changed since it was
read. That hash binds the **original** only. A caller that wants to show a human "this is what will change" has no
way to ensure that what was shown is exactly what is later written: a second call recomputes from its own arguments.
`replace_text` has `dry_run`, which reports a change without writing, and also no binding to a later apply.

## Proposal

Add a preview step whose result carries a token, and an apply step that accepts only that token.

1. `preview_sections(edits[]) -> { items: [{ original, replacement, diff, covers_children, token }] }`. Same
   addressing and validation as `edit_sections` (heading path, occurrence, scope, `AMBIGUOUS`, `HEADING_LEVEL`).
   Writes nothing.
2. `apply_sections(tokens[])` writes the previewed result, all-or-nothing like `edit_sections`.

**Token.** blake3 over the canonical note path, the section byte range, the hash of the original bytes of that
range, and the hash of the replacement bytes, encoded as a short opaque string. The server holds no state: `apply`
decodes the request, re-reads the note, recomputes the original hash and the replacement from the carried edit, and
refuses with `STALE` if either differs. The edit itself (operation and content) travels inside the token or is
re-sent beside it; the open question below decides which.

**Why this is more than `expected_hash`.** The replacement is bound too, so a caller cannot preview one text and
apply another, and a model cannot be talked into "apply" with changed content after the human approved the diff.

## Open questions (need CireSnave, via pm-ants)

- **D2:** does the replacement include the heading line? Default in this note: no, body only; heading change stays
  `rename`.
- **D4:** token lifetime. A stateless token is valid until the bytes change; a clock expiry would need server
  state or a signed timestamp. Recommended: no expiry, staleness alone decides.
- **Carrying the edit.** Embedding the replacement text in the token makes it large; re-sending it beside the token
  and checking its hash is smaller and equally safe. Recommended: re-send and verify.
- **Interaction with the ledger writer** (SPEC-STEP1 AnalysAnt section): a ledger append in the same batch needs the
  token to bind the ledger revision as well. Not designed here; it waits on the AnalysAnt interface and on
  CireSnave reading the spec.

## Consequences if accepted

- Two new tools; `edit_sections` is unchanged and stays the one-call path.
- Property tests with sabotage checks must cover: any single changed byte in the original or the replacement refuses.
- Upstream md-mcp is not asked to take this (board 566: no third-party contact until CireSnave answers).
