// SPDX-License-Identifier: MIT
//! Tests for `editant::preview` (ADR-0031). An integration test, so it also compiles on Windows.

use editant::preview::{apply, preview};
use editant::{Code, Edit, Operation, Scope, patch_sections};

const NOTE: &str = "## A\n\nalpha\n\n## B\n\nbeta\n\n## C\n\ngamma\n";

fn edit(heading: &str, content: &str) -> Edit {
    Edit {
        heading_path: vec![heading.to_string()],
        operation: Some(Operation::Replace),
        scope: Scope::Section,
        content: Some(content.to_string()),
        ..Edit::default()
    }
}

#[test]
fn apply_returns_exactly_the_previewed_bytes() {
    let e = [edit("B", "BETA\n")];
    let p = preview("n.md", NOTE, &e).unwrap();
    assert_eq!(apply("n.md", NOTE, &e, &p.token).unwrap(), p.replacement);
    assert_eq!(p.replacement, patch_sections(NOTE, &e).unwrap());
    assert_eq!(p.diff, "-beta\n+BETA\n");
}

#[test]
fn any_single_changed_byte_of_the_note_is_stale() {
    let e = [edit("B", "BETA\n")];
    let t = preview("n.md", NOTE, &e).unwrap().token;
    for i in 0..NOTE.len() {
        let mut bytes = NOTE.as_bytes().to_vec();
        bytes[i] = if bytes[i] == b'x' { b'y' } else { b'x' };
        let changed = String::from_utf8(bytes).unwrap();
        let r = apply("n.md", &changed, &e, &t);
        assert_eq!(r.unwrap_err().code, Code::Stale, "byte {i}");
    }
}

#[test]
fn a_different_edit_or_path_is_stale() {
    let e = [edit("B", "BETA\n")];
    let t = preview("n.md", NOTE, &e).unwrap().token;
    let other = [edit("B", "EVIL\n")];
    assert_eq!(
        apply("n.md", NOTE, &other, &t).unwrap_err().code,
        Code::Stale
    );
    assert_eq!(apply("m.md", NOTE, &e, &t).unwrap_err().code, Code::Stale);
    assert_eq!(
        apply("n.md", NOTE, &e, "pv1-0").unwrap_err().code,
        Code::Stale
    );
}

#[test]
fn an_edit_that_no_longer_resolves_is_stale_not_a_write() {
    let e = [edit("B", "BETA\n")];
    let t = preview("n.md", NOTE, &e).unwrap().token;
    let without_b = "## A\n\nalpha\n";
    assert_eq!(
        apply("n.md", without_b, &e, &t).unwrap_err().code,
        Code::Stale
    );
}

#[test]
fn no_clock_expiry_the_same_bytes_apply_again() {
    let e = [edit("B", "BETA\n")];
    let p = preview("n.md", NOTE, &e).unwrap();
    assert_eq!(apply("n.md", NOTE, &e, &p.token).unwrap(), p.replacement);
    assert_eq!(apply("n.md", NOTE, &e, &p.token).unwrap(), p.replacement);
}

#[test]
fn crlf_and_lf_sources_share_a_token_and_a_result() {
    let e = [edit("B", "BETA\n")];
    let crlf = NOTE.replace('\n', "\r\n");
    let p = preview("n.md", NOTE, &e).unwrap();
    let pc = preview("n.md", &crlf, &e).unwrap();
    assert_eq!(p.token, pc.token);
    // The write keeps the note's CRLF: only the edited text changes.
    let written = apply("n.md", &crlf, &e, &p.token).unwrap();
    assert_eq!(written, p.replacement.replace('\n', "\r\n"));
    assert!(
        written.contains("## A\r\n\r\nalpha\r\n"),
        "untouched bytes keep CRLF"
    );
}

#[test]
fn bytes_outside_the_edit_are_identical_on_a_crlf_note_with_a_bom() {
    let e = [edit("B", "BETA\n")];
    let src = format!("\u{feff}{}", NOTE.replace('\n', "\r\n"));
    let t = preview("n.md", &src, &e).unwrap().token;
    let out = apply("n.md", &src, &e, &t).unwrap();
    let (a, b) = ("\u{feff}## A\r\n\r\nalpha\r\n\r\n", "## C\r\n\r\ngamma\r\n");
    assert!(out.starts_with(a) && out.ends_with(b), "{out:?}");
    assert_eq!(out, src.replace("beta", "BETA"));
}

#[test]
fn a_note_with_mixed_endings_is_refused_by_preview_and_apply_and_nothing_is_changed() {
    let e = [edit("B", "BETA\n")];
    for src in [
        "## A\r\n\r\nalpha\n\n## B\n\nbeta\n",
        "## A\r\n\r\nalpha\r\n\r\n## B\r\n\r\nbeta\n",
        "## A\n\nalpha\r\n## B\n\nbeta\n",
        "## A\n\nalpha\r## B\n\nbeta\n",
    ] {
        let err = preview("n.md", src, &e).unwrap_err();
        assert_eq!(err[0].error.code, Code::Encoding, "{src:?}");
        let fake = preview("n.md", &src.replace("\r\n", "\n").replace('\r', "\n"), &e)
            .unwrap()
            .token;
        assert_eq!(
            apply("n.md", src, &e, &fake).unwrap_err().code,
            Code::Encoding
        );
    }
}

#[test]
fn a_token_is_not_consumed_it_is_refused_only_when_the_note_no_longer_matches() {
    // An edit that changes the note: after it is applied the note differs, so the same token is refused.
    let e = [edit("B", "BETA\n")];
    let t = preview("n.md", NOTE, &e).unwrap().token;
    let once = apply("n.md", NOTE, &e, &t).unwrap();
    assert_eq!(apply("n.md", &once, &e, &t).unwrap_err().code, Code::Stale);
    // The same call against the unchanged note is accepted again: apply is a pure function of its inputs.
    assert_eq!(apply("n.md", NOTE, &e, &t).unwrap(), once);

    // An edit that leaves the note byte-for-byte as it was: the token still matches afterwards, so applying again is accepted.
    let same = [edit("B", "\nbeta\n\n")];
    assert_eq!(
        patch_sections(NOTE, &same).unwrap(),
        NOTE,
        "the fixture edit must be a no-op"
    );
    let t2 = preview("n.md", NOTE, &same).unwrap().token;
    let first = apply("n.md", NOTE, &same, &t2).unwrap();
    assert_eq!(first, NOTE);
    assert_eq!(apply("n.md", &first, &same, &t2).unwrap(), NOTE);
}
