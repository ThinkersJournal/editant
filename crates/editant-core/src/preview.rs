// SPDX-License-Identifier: MIT
//! Token-bound preview and apply for section edits ([ADR-0031](../../../docs/adr/0031-token-bound-preview-and-apply.md)).
//!
//! [`preview`] computes what [`patch_sections`] would write and returns it with a token. [`apply`] recomputes
//! the result from the bytes it is given now and returns it **only if** the token matches the path, the
//! current note and the recomputed result. So the bytes `apply` returns are exactly the previewed bytes, or
//! nothing is returned ([`Code::Stale`]). The token carries no state and no clock: it goes stale only when
//! a byte of the note, the edit or the path differs (PM ruling 2026-12-17, reversible).
//!
//! This module is pure: it neither reads nor writes files. A caller writes what `apply` returns.

use crate::error::{Code, Error};
use crate::patch::{BatchError, Edit, patch_sections};
use crate::text::normalize_newlines;

const PREFIX: &str = "pv1-";

/// What an edit batch would do, bound to a token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    /// The note as it was (LF-normalised).
    pub original: String,
    /// The note as it would be after the edits.
    pub replacement: String,
    /// The changed lines only: `-` removed, `+` added, between the common head and tail lines.
    pub diff: String,
    /// Opaque; pass it to [`apply`] with the same path and edits.
    pub token: String,
}

fn token_for(path: &str, before: &str, after: &str) -> String {
    let mut h = blake3::Hasher::new();
    for part in [path, before, after] {
        h.update(&(part.len() as u64).to_le_bytes());
        h.update(part.as_bytes());
    }
    format!("{PREFIX}{}", h.finalize().to_hex())
}

fn line_diff(before: &str, after: &str) -> String {
    let a: Vec<&str> = before.split_inclusive('\n').collect();
    let b: Vec<&str> = after.split_inclusive('\n').collect();
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let mut out = String::new();
    for l in &a[head..a.len() - tail] {
        out.push('-');
        out.push_str(l);
    }
    for l in &b[head..b.len() - tail] {
        out.push('+');
        out.push_str(l);
    }
    out
}

/// Put back the line endings and BOM that `normalize_newlines` removed, so that a write changes only the
/// edited text. A note whose every line break is CRLF gets CRLF back; a note with a BOM keeps it. Mixed
/// endings never get here ([`refuse_mixed_endings`]).
fn restore_eol(source: &str, text: String) -> String {
    let (bom, body) = match source.strip_prefix('\u{feff}') {
        Some(rest) => ("\u{feff}", rest),
        None => ("", source),
    };
    let crlf = body.matches("\r\n").count();
    let uniform_crlf =
        crlf > 0 && body.matches('\n').count() == crlf && body.matches('\r').count() == crlf;
    let text = if uniform_crlf {
        text.replace('\n', "\r\n")
    } else {
        text
    };
    format!("{bom}{text}")
}

/// Refuse a note whose line endings are mixed (CRLF with bare LF, or any lone CR): a write could not keep
/// every byte outside the edit identical, and we refuse rather than change bytes the edit never touched.
fn refuse_mixed_endings(source: &str) -> Result<(), Error> {
    let body = source.strip_prefix('\u{feff}').unwrap_or(source);
    let crlf = body.matches("\r\n").count();
    let cr = body.matches('\r').count();
    let lf = body.matches('\n').count();
    if cr != crlf || (crlf > 0 && lf != crlf) {
        return Err(Error::new(
            Code::Encoding,
            "the note has mixed line endings (CRLF with LF, or a lone CR); preview and apply refuse it so no byte outside the edit changes. Make the endings uniform first",
        ));
    }
    Ok(())
}

/// Compute the result of `edits` on `source` without writing, bound to `path` and to these bytes.
///
/// # Errors
/// The same per-item errors as [`patch_sections`].
pub fn preview(path: &str, source: &str, edits: &[Edit]) -> Result<Preview, Vec<BatchError>> {
    refuse_mixed_endings(source).map_err(|error| vec![BatchError { index: 0, error }])?;
    let original = normalize_newlines(source).into_owned();
    let replacement = patch_sections(&original, edits)?;
    Ok(Preview {
        token: token_for(path, &original, &replacement),
        diff: line_diff(&original, &replacement),
        original,
        replacement,
    })
}

/// Return the previewed bytes if, and only if, `token` still describes this `path`, these `source` bytes and
/// these `edits`. The returned text is the result `patch_sections` computes **now**, and it is returned
/// only after its hash matched the token, so it cannot differ from what was previewed.
///
/// # Errors
/// [`Code::Stale`] when anything differs, including an edit that no longer resolves.
pub fn apply(path: &str, source: &str, edits: &[Edit], token: &str) -> Result<String, Error> {
    let stale = || {
        Error::new(
            Code::Stale,
            "the note, the edit or the path changed since the preview; preview again",
        )
    };
    refuse_mixed_endings(source)?;
    let original = normalize_newlines(source);
    let replacement = patch_sections(&original, edits).map_err(|_| stale())?;
    if token_for(path, &original, &replacement) == token {
        Ok(restore_eol(source, replacement))
    } else {
        Err(stale())
    }
}

// --- with the AnalysAnt ledger (SPEC-STEP1 1.9) ----------------------------------------------------

/// A note edit and the ledger update it implies, bound to one token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerPreview {
    pub preview: Preview,
    pub ledger_original: String,
    pub ledger_replacement: String,
    /// Binds the path, the note before and after, and the ledger before and after.
    pub token: String,
}

/// Why a ledger preview failed.
#[derive(Clone, Debug)]
pub enum LedgerPreviewError {
    Edits(Vec<BatchError>),
    Ledger(Error),
}

fn ledger_token(path: &str, before: &str, after: &str, lbefore: &str, lafter: &str) -> String {
    let mut h = blake3::Hasher::new();
    for part in [path, before, after, lbefore, lafter] {
        h.update(&(part.len() as u64).to_le_bytes());
        h.update(part.as_bytes());
    }
    format!("pv1l-{}", h.finalize().to_hex())
}

/// Like [`preview`], plus the ledger events the edit implies, all bound by one token.
///
/// # Errors
/// [`LedgerPreviewError::Edits`] as [`preview`]; [`LedgerPreviewError::Ledger`] when the ledger cannot be used
/// or the claims cannot be matched without guessing.
pub fn preview_with_ledger(
    path: &str,
    source: &str,
    edits: &[Edit],
    ledger_text: &str,
) -> Result<LedgerPreview, LedgerPreviewError> {
    let p = preview(path, source, edits).map_err(LedgerPreviewError::Edits)?;
    let update = crate::ledger_write::propose(path, &p.replacement, ledger_text)
        .map_err(LedgerPreviewError::Ledger)?;
    Ok(LedgerPreview {
        token: ledger_token(
            path,
            &p.original,
            &p.replacement,
            ledger_text,
            &update.ledger,
        ),
        ledger_original: ledger_text.to_string(),
        ledger_replacement: update.ledger,
        preview: p,
    })
}

/// Return `(note, ledger)` only if `token` still describes this path, these note bytes, these edits and these
/// ledger bytes; both results are recomputed now and returned only after their hashes matched the token.
///
/// # Errors
/// [`Code::Stale`] when anything differs.
pub fn apply_with_ledger(
    path: &str,
    source: &str,
    edits: &[Edit],
    ledger_text: &str,
    token: &str,
) -> Result<(String, String), Error> {
    let stale = || {
        Error::new(
            Code::Stale,
            "the note, the ledger, the edit or the path changed since the preview; preview again",
        )
    };
    refuse_mixed_endings(source)?;
    let original = normalize_newlines(source);
    let replacement = patch_sections(&original, edits).map_err(|_| stale())?;
    let update =
        crate::ledger_write::propose(path, &replacement, ledger_text).map_err(|_| stale())?;
    if ledger_token(path, &original, &replacement, ledger_text, &update.ledger) == token {
        Ok((restore_eol(source, replacement), update.ledger))
    } else {
        Err(stale())
    }
}
