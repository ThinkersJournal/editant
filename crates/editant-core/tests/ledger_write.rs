// SPDX-License-Identifier: MIT
//! The AnalysAnt ledger writer (SPEC-STEP1 1.9) bound to the token-bound preview/apply (ADR-0031).

use analysant_core::ledger_file::{self, Event};
use editant_core::ledger_write::propose;
use editant_core::preview::{apply_with_ledger, preview_with_ledger};
use editant_core::{Code, Edit, Operation, Scope};

// AnalysAnt extracts claims from list items (and table cells, bold, code spans), not from plain paragraphs.
const DOC: &str = "n.md";
const S1: &str =
    "The service reads every note from the vault directory before it starts answering any request.";
const S1_EDITED: &str = "The service reads every note from the vault directory before it starts answering any client request.";
const S2: &str = "Backups are written to a separate disk once every night by the scheduler.";

fn note(a: &str, b: &str) -> String {
    format!("# Notes\n\n## Run\n\n- {a}\n- {b}\n")
}

fn replace_edit(heading: &str, content: &str) -> Edit {
    Edit {
        heading_path: vec![heading.to_string()],
        operation: Some(Operation::Replace),
        scope: Scope::Body,
        content: Some(content.to_string()),
        ..Edit::default()
    }
}

fn events(text: &str) -> Vec<Event> {
    ledger_file::parse(text).expect("the ledger we wrote parses")
}

#[test]
fn a_first_write_mints_every_claim_and_the_file_parses() {
    let u = propose(DOC, &note(S1, S2), "").unwrap();
    let ev = events(&u.ledger);
    let minted = ev
        .iter()
        .filter(|e| matches!(e, Event::Minted { .. }))
        .count();
    assert!(minted >= 2, "minted {minted}: {}", u.ledger);
    assert!(u.ledger.starts_with("{\"type\":\"format\""));
}

#[test]
fn a_small_edit_revises_the_same_unit_and_keeps_old_text() {
    let first = propose(DOC, &note(S1, S2), "").unwrap().ledger;
    let second = propose(DOC, &note(S1_EDITED, S2), &first).unwrap().ledger;
    let ev = events(&second);
    assert!(
        ev.iter()
            .any(|e| matches!(e, Event::Revised { text, .. } if text == S1_EDITED)),
        "{second}"
    );
    // Old text is never deleted: every earlier line is still in the new file, byte for byte.
    for line in first.lines() {
        assert!(
            second.lines().any(|l| l == line),
            "lost ledger line: {line}"
        );
    }
}

#[test]
fn an_unchanged_note_appends_nothing() {
    let first = propose(DOC, &note(S1, S2), "").unwrap().ledger;
    let again = propose(DOC, &note(S1, S2), &first).unwrap();
    assert_eq!(again.ledger, first);
    assert_eq!(again.appended, 0);
}

#[test]
fn the_ledger_is_part_of_the_token() {
    let src = note(S1, S2);
    let ledger = propose(DOC, &src, "").unwrap().ledger;
    let e = [replace_edit("Run", &format!("- {S1_EDITED}\n- {S2}\n"))];
    let p = preview_with_ledger(DOC, &src, &e, &ledger).unwrap();
    let (n, l) = apply_with_ledger(DOC, &src, &e, &ledger, &p.token).unwrap();
    assert_eq!(
        (n, l),
        (p.preview.replacement.clone(), p.ledger_replacement.clone())
    );
    assert_ne!(
        p.ledger_replacement, ledger,
        "the edit must reach the ledger"
    );

    // The ledger moved on between preview and apply: stale, nothing returned.
    let moved = propose(
        DOC,
        &note(
            "Another claim that is quite different from the rest of them here.",
            S2,
        ),
        &ledger,
    )
    .unwrap()
    .ledger;
    let err = apply_with_ledger(DOC, &src, &e, &moved, &p.token).unwrap_err();
    assert_eq!(err.code, Code::Stale);
}

#[test]
fn every_single_changed_ledger_byte_is_stale() {
    let src = note(S1, S2);
    let ledger = propose(DOC, &src, "").unwrap().ledger;
    let e = [replace_edit("Run", &format!("- {S1_EDITED}\n- {S2}\n"))];
    let t = preview_with_ledger(DOC, &src, &e, &ledger).unwrap().token;
    for i in 0..ledger.len() {
        let mut b = ledger.as_bytes().to_vec();
        b[i] = if b[i] == b'~' { b'!' } else { b'~' };
        let changed = String::from_utf8_lossy(&b).into_owned();
        let r = apply_with_ledger(DOC, &src, &e, &changed, &t);
        assert_eq!(r.unwrap_err().code, Code::Stale, "ledger byte {i}");
    }
}

#[test]
fn a_ledger_the_writer_cannot_parse_refuses_instead_of_overwriting() {
    let e = [replace_edit("Run", &format!("- {S1_EDITED}\n- {S2}\n"))];
    let bad = "not a ledger\n";
    assert!(preview_with_ledger(DOC, &note(S1, S2), &e, bad).is_err());
}

#[test]
fn identical_claims_added_or_removed_are_refused_not_guessed() {
    let two = format!("# N\n\n## Run\n\n- {S1}\n- {S1}\n- {S2}\n");
    let first = propose(DOC, &two, "").unwrap().ledger;
    let one = format!("# N\n\n## Run\n\n- {S1}\n- {S2}\n");
    assert_eq!(
        propose(DOC, &one, &first).unwrap_err().code,
        Code::Ambiguous
    );
    let three = format!("# N\n\n## Run\n\n- {S1}\n- {S1}\n- {S1}\n- {S2}\n");
    assert_eq!(
        propose(DOC, &three, &first).unwrap_err().code,
        Code::Ambiguous
    );
    // Unchanged duplicates are fine.
    assert_eq!(propose(DOC, &two, &first).unwrap().appended, 0);
}

#[test]
fn an_unrelated_rewrite_is_gone_plus_minted_never_a_revision() {
    let first = propose(DOC, &note(S1, S2), "").unwrap().ledger;
    let other = "Cats sleep most of the day and hunt at dusk across the neighbouring gardens.";
    let second = propose(DOC, &note(other, S2), &first).unwrap().ledger;
    let ev = events(&second);
    assert!(
        ev.iter().any(|e| matches!(e, Event::Gone { .. })),
        "{second}"
    );
    assert!(
        ev.iter()
            .any(|e| matches!(e, Event::Minted { text, .. } if text == other)),
        "{second}"
    );
    assert!(
        !ev.iter()
            .any(|e| matches!(e, Event::Revised { text, .. } if text == other)),
        "{second}"
    );
}

/// Policy: ANY difference in the note or the ledger bytes since the preview is stale, even when the edit would
/// still produce the very same result. These two tests are what fail if the "before" parts leave the token.
#[test]
fn a_different_note_that_yields_the_same_result_is_still_stale() {
    let edit_run = [replace_edit("Run", &format!("- {S1_EDITED}\n- {S2}\n"))];
    // Same heading structure, different Run body: replacing the body gives the same result for both.
    let src_a = note(S1, S2);
    let src_b = note(
        "A different first claim that the replacement will overwrite anyway today.",
        S2,
    );
    let ledger = "";
    let p = preview_with_ledger(DOC, &src_a, &edit_run, ledger).unwrap();
    let again = preview_with_ledger(DOC, &src_b, &edit_run, ledger).unwrap();
    assert_eq!(
        p.preview.replacement, again.preview.replacement,
        "premise: same result from both sources"
    );
    assert_eq!(
        apply_with_ledger(DOC, &src_b, &edit_run, ledger, &p.token)
            .unwrap_err()
            .code,
        Code::Stale
    );
}

#[test]
fn a_different_ledger_text_that_yields_the_same_result_is_still_stale() {
    let src = note(S1, S2);
    let ledger = propose(DOC, &src, "").unwrap().ledger;
    let e = [replace_edit("Run", &format!("- {S1_EDITED}\n- {S2}\n"))];
    let p = preview_with_ledger(DOC, &src, &e, &ledger).unwrap();
    // Trailing blank lines do not parse as events, so the new ledger is byte-identical.
    let padded = format!("{ledger}\n\n");
    let again = preview_with_ledger(DOC, &src, &e, &padded).unwrap();
    assert_eq!(
        p.ledger_replacement, again.ledger_replacement,
        "premise: same result from both ledgers"
    );
    assert_eq!(
        apply_with_ledger(DOC, &src, &e, &padded, &p.token)
            .unwrap_err()
            .code,
        Code::Stale
    );
}
