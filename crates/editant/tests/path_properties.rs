// SPDX-License-Identifier: MIT
//! Property tests for path handling: what the vault accepts as a relative path is always a clean,
//! jailed, `/`-joined path, and segment arrays round-trip.
//!
//! Checked by deliberate breakage: accepting a `..` component fails `a_parent_component_is_always_refused`;
//! comparing protected directory names case-sensitively fails `a_protected_directory_is_refused_in_any_case`.

use editant::{Code, Vault, join_segments, split_rel};
use proptest::prelude::*;

/// Path-ish text: letters, dots, separators of both kinds, a colon, a space and a few multi-byte characters.
fn pathish() -> impl Strategy<Value = String> {
    "[a-zA-Z0-9.:/\\\\ é中~-]{0,40}"
}

/// A valid segment: not empty, not `.` or `..`, no separator, no NUL.
fn segment() -> impl Strategy<Value = String> {
    "[a-zA-Z0-9 .é中~:-]{1,16}".prop_filter("not . or ..", |s| s != "." && s != "..")
}

proptest! {
    /// Whatever `validate_rel` accepts is clean: non-empty, no empty, `.` or `..` component, no leading `/`.
    #[test]
    fn an_accepted_path_is_clean(rel in pathish()) {
        if let Ok(clean) = Vault::validate_rel(&rel) {
            prop_assert!(!clean.is_empty());
            prop_assert!(!clean.starts_with('/'));
            for seg in clean.split('/') {
                prop_assert!(!seg.is_empty(), "empty segment in {clean:?}");
                prop_assert!(seg != "." && seg != "..", "{seg:?} in {clean:?}");
            }
            // Cleaning is idempotent.
            prop_assert_eq!(Vault::validate_rel(&clean).unwrap(), clean);
        }
    }

    /// A `..` component anywhere is refused, whatever surrounds it.
    #[test]
    fn a_parent_component_is_always_refused(a in "[a-z]{0,6}", b in "[a-z]{0,6}") {
        let rel = if a.is_empty() { format!("../{b}") } else { format!("{a}/../{b}") };
        let e = Vault::validate_rel(&rel).unwrap_err();
        prop_assert_eq!(e.code, Code::Traversal);
    }

    /// An absolute path is refused.
    #[test]
    fn an_absolute_path_is_refused(rest in "[a-z]{1,8}(/[a-z]{1,8}){0,3}") {
        let e = Vault::validate_rel(&format!("/{rest}")).unwrap_err();
        prop_assert_eq!(e.code, Code::Traversal);
    }

    /// A note path that is accepted is a `.md` file outside the protected directories.
    #[test]
    fn an_accepted_note_path_is_a_markdown_file_outside_protected_dirs(rel in pathish()) {
        if let Ok(clean) = Vault::validate_note_rel(&rel) {
            prop_assert!(clean.ends_with(".md"));
            prop_assert!(!Vault::is_internal_path(&clean));
        }
    }

    /// A protected directory is refused as the first component of a note path, in any letter case.
    #[test]
    fn a_protected_directory_is_refused_in_any_case(
        flips in proptest::collection::vec(any::<bool>(), 4),
        tail in "[a-z]{1,8}",
    ) {
        let name: String = ".git".chars().zip(flips.iter().cycle()).map(|(c, up)| {
            if *up { c.to_ascii_uppercase() } else { c }
        }).collect();
        let e = Vault::validate_note_rel(&format!("{name}/{tail}.md")).unwrap_err();
        prop_assert_eq!(e.code, Code::Traversal);
    }

    /// Valid segments join and split back to themselves.
    #[test]
    fn segments_round_trip(segs in proptest::collection::vec(segment(), 0..6)) {
        let joined = join_segments(&segs).unwrap();
        prop_assert_eq!(split_rel(&joined), segs);
    }

    /// A segment with a separator, NUL, or that is empty, `.` or `..` is refused with `SEGMENT`.
    #[test]
    fn a_bad_segment_is_refused(
        before in proptest::collection::vec(segment(), 0..3),
        bad in prop_oneof![
            Just(String::new()),
            Just(".".to_string()),
            Just("..".to_string()),
            "[a-z]{0,4}[/\\\\\0][a-z]{0,4}",
        ],
    ) {
        let mut segs = before;
        segs.push(bad);
        let e = join_segments(&segs).unwrap_err();
        prop_assert_eq!(e.code, Code::Segment);
    }
}
