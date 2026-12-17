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

/// Compute the result of `edits` on `source` without writing, bound to `path` and to these bytes.
///
/// # Errors
/// The same per-item errors as [`patch_sections`].
pub fn preview(path: &str, source: &str, edits: &[Edit]) -> Result<Preview, Vec<BatchError>> {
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
    let original = normalize_newlines(source);
    let replacement = patch_sections(&original, edits).map_err(|_| stale())?;
    if token_for(path, &original, &replacement) == token {
        Ok(replacement)
    } else {
        Err(stale())
    }
}
