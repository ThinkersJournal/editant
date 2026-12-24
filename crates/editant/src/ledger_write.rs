// SPDX-License-Identifier: MIT
//! The AnalysAnt ledger writer (SPEC-STEP1 1.9): the ledger events a note edit implies.
//!
//! Pure: it takes the note's new text and the current ledger **text** and returns the new ledger text. It
//! never touches a file; the caller writes the note and the ledger together (a transaction), and
//! [`crate::preview`] binds both results into one token so neither can be written other than as previewed.
//!
//! Rules (analysant `docs/LEDGER-WRITER-CONFORMANCE.md`, as relayed in SPEC-STEP1 section 8): ids come from
//! `analysant_core` (never reimplemented), claims come from its extractor, `reidentify` decides
//! revised/moved/gone/minted against the file's state, the file keeps every earlier event (union, nothing
//! deleted), and an unparsable ledger is an error, never overwritten.

use analysant_core::identity::{IdentityParams, observations, reidentify};
use analysant_core::ledger_file::{self, Event};
use analysant_core::{English, Ledger, Markdown, extract_document};

use crate::error::{Code, Error};

/// Where the ledger lives, relative to the vault root (analysant `ledger_file::LEDGER_PATH`).
/// The AnalysAnt project directory; its presence turns ledger maintenance on.
pub const LEDGER_DIR: &str = ".analysant";

/// Where the ledger lives, relative to the vault root (analysant `ledger_file::LEDGER_PATH`).
pub const LEDGER_PATH: &str = ".analysant/ledger.jsonl";

/// The writer lock (analysant LEDGER-WRITER-CONFORMANCE rule 4): created exclusively by a writer for the whole
/// read, merge, write, rename; removed last. A writer that cannot create it refuses.
pub const LEDGER_LOCK_PATH: &str = ".analysant/ledger.lock";

/// How alike two claims must be to count as one claim edited, as a share of 1000. **400**: AnalysAnt's stated
/// default (`docs/PERMILLE-PILOT.md`, "Stated default"; its pilot says to err high only within 400-600, because
/// 600 and up loses links: 700 lost 49 of 73). Answered by the analysant lane 2026-12-17. Changing it changes
/// ledger output (note it in the CHANGELOG).
pub const EDIT_SIMILARITY_PERMILLE: u32 = 400;

/// The ledger after a note edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerUpdate {
    /// The full new ledger file text (format header, canonical order, final newline).
    pub ledger: String,
    /// How many events this edit added.
    pub appended: usize,
}

fn ledger_err(e: &impl std::fmt::Display) -> Error {
    Error::new(
        Code::Conflict,
        format!("the AnalysAnt ledger cannot be used: {e}"),
    )
}

/// The new ledger for `document` after its text became `note_after`, given the current ledger text
/// (empty for none).
///
/// # Errors
/// [`Code::Conflict`] when the ledger does not parse or merge (it is left as it is); [`Code::Ambiguous`] when
/// the claims cannot be matched to the ledger's units without guessing (identical sentences added or removed):
/// the edit is refused rather than recorded with a guessed history.
pub fn propose(document: &str, note_after: &str, ledger_text: &str) -> Result<LedgerUpdate, Error> {
    let prior = ledger_file::parse(ledger_text).map_err(|e| ledger_err(&e))?;
    let state = ledger_file::state(&prior).map_err(|e| ledger_err(&e))?;

    let pack = English::new();
    let mut scratch = Ledger::default();
    let doc = extract_document(&Markdown, &pack, &mut scratch, document, note_after);
    let observed = observations(&pack, &doc);
    let re = reidentify(
        &pack,
        document,
        &state,
        &observed,
        IdentityParams {
            edit_similarity_permille: EDIT_SIMILARITY_PERMILLE,
        },
    );
    if !re.ambiguities.is_empty() {
        return Err(Error::new(
            Code::Ambiguous,
            format!(
                "{} claim(s) in {document} cannot be matched to the AnalysAnt ledger without guessing ({}); the edit is refused",
                re.ambiguities.len(),
                re.ambiguities[0].reason
            ),
        ));
    }

    let appended = re.events.len();
    let merged = ledger_file::merge(&prior, &re.events).map_err(|e| ledger_err(&e))?;
    let events: Vec<Event> = merged.events;
    let ledger = if events.is_empty() {
        String::new()
    } else {
        ledger_file::render(&events)
    };
    Ok(LedgerUpdate { ledger, appended })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ledger_paths_sit_under_the_project_directory() {
        assert_eq!(LEDGER_DIR, ".analysant");
        assert_eq!(LEDGER_PATH, ".analysant/ledger.jsonl");
        assert_eq!(LEDGER_LOCK_PATH, ".analysant/ledger.lock");
        assert!(LEDGER_PATH.starts_with(LEDGER_DIR));
        assert!(LEDGER_LOCK_PATH.starts_with(LEDGER_DIR));
    }

    #[test]
    fn the_similarity_default_is_four_hundred_permille() {
        assert_eq!(EDIT_SIMILARITY_PERMILLE, 400);
    }

    #[test]
    fn a_ledger_that_does_not_parse_is_a_conflict_that_names_the_ledger() {
        let e = propose("n.md", "A claim is here.\n", "this is not a ledger\n").unwrap_err();
        assert_eq!(e.code, Code::Conflict);
        assert!(e.message.contains("AnalysAnt ledger"), "{}", e.message);
    }

    #[test]
    fn an_empty_note_and_an_empty_ledger_stay_empty() {
        let u = propose("n.md", "", "").unwrap();
        assert_eq!(u.appended, 0);
        assert_eq!(u.ledger, "");
    }

    #[test]
    fn a_first_claim_is_one_event_and_a_second_proposal_with_the_same_text_adds_none() {
        let note = "# Notes\n\n## Run\n\n- The service reads every note from the vault directory before it starts answering any request.\n";
        let first = propose("n.md", note, "").unwrap();
        assert!(first.appended == 1);
        assert!(first.ledger.ends_with('\n'));
        let again = propose("n.md", note, &first.ledger).unwrap();
        assert_eq!(again.appended, 0);
        assert_eq!(again.ledger, first.ledger);
    }
}
