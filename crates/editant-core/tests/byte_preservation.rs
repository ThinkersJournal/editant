// SPDX-License-Identifier: MIT
//! Property tests: an edit changes only the bytes it addresses.
//!
//! Sabotage record (2026-12-17, run on Linux against the real code): (1) `patch_sections` splices
//! one byte too far -> `replace_touches_only_its_section` and `delete_removes_only_its_section`
//! fail; (2) `remove_key` drains one line too many -> `remove_property_drops_only_its_line` fails.
//! No sabotage of `set_property` was tried, so `set_property_preserves_other_lines` is unproven.

use editant_core::frontmatter::{remove_property, set_property};
use editant_core::{Edit, Operation, Scope, patch_sections};
use proptest::prelude::*;
use serde_json::json;

/// A body line that cannot be mistaken for a heading, fence, rule or frontmatter delimiter.
fn body_line() -> impl Strategy<Value = String> {
    "[a-zA-Z0-9 .,;:é中🦀-]{1,24}".prop_filter("not blank / not a rule", |s| {
        let t = s.trim();
        !t.is_empty() && !t.chars().all(|c| c == '-' || c == ' ')
    })
}

fn section_body() -> impl Strategy<Value = String> {
    prop::collection::vec(body_line(), 0..4).prop_map(|ls| {
        if ls.is_empty() {
            String::new()
        } else {
            format!("{}\n\n", ls.join("\n"))
        }
    })
}

/// Sections `## s0 … ## sN` with generated bodies; returns the pieces so the test can reassemble.
fn doc_parts() -> impl Strategy<Value = Vec<String>> {
    prop::collection::vec(section_body(), 2..6)
}

fn assemble(bodies: &[String]) -> String {
    bodies
        .iter()
        .enumerate()
        .map(|(i, b)| format!("## s{i}\n\n{b}"))
        .collect()
}

proptest! {
    /// `replace_text` and `set_property`, as the tools use them (patch, then restore the note's endings), keep
    /// every byte outside the edit on LF, CRLF and BOM+CRLF notes.
    #[test]
    fn replace_text_and_set_property_keep_line_endings_and_bom(
        bodies in doc_parts(), crlf in any::<bool>(), bom in any::<bool>(),
    ) {
        use editant_core::text::restore_eol;
        let conv = |s: &str| {
            let t = if crlf { s.replace('\n', "\r\n") } else { s.to_string() };
            if bom { format!("\u{feff}{t}") } else { t }
        };
        let source = conv(&format!("---\nk: 1\n---\n{}", assemble(&bodies)));
        let out = restore_eol(&source, set_property(&source, "z", &json!(2)).unwrap());
        let tail = conv(&assemble(&bodies)).trim_start_matches('\u{feff}').to_string();
        prop_assert!(out.ends_with(&tail), "{out:?}");
        prop_assert!(out.contains("z: 2"));
        prop_assert_eq!(out.starts_with('\u{feff}'), bom);
        prop_assert_eq!(out.contains('\r'), crlf);
        if crlf { prop_assert_eq!(out.matches('\n').count(), out.matches("\r\n").count()); }
        let (r, _) = editant_core::replace_text(&source, &[editant_core::Replacement {
            find: "## s0".into(), replace: "## S0".into(), heading_path: vec![], occurrence: None,
            scope: Scope::Section, replace_all: false, expected_count: None, expected_hash: None,
        }]).unwrap();
        let r = restore_eol(&source, r);
        prop_assert_eq!(r, source.replacen("## s0", "## S0", 1));
    }

    /// Through `preview` + `apply`, on LF, CRLF and BOM+CRLF notes, only the edited section's bytes change:
    /// everything before it and after it is identical to the original bytes.
    #[test]
    fn apply_changes_only_the_edited_section_on_lf_crlf_and_bom_notes(
        bodies in doc_parts(), pick in 0usize..8, new in body_line(), crlf in any::<bool>(), bom in any::<bool>(),
    ) {
        let k = pick % bodies.len();
        let conv = |s: &str| {
            let t = if crlf { s.replace('\n', "\r\n") } else { s.to_string() };
            if bom { format!("\u{feff}{t}") } else { t }
        };
        let source = conv(&assemble(&bodies));
        let edit = Edit {
            heading_path: vec![format!("s{k}")],
            operation: Some(Operation::Replace),
            scope: Scope::Section,
            content: Some(format!("{new}\n")),
            ..Edit::default()
        };
        let p = editant_core::preview::preview("n.md", &source, std::slice::from_ref(&edit)).unwrap();
        let out = editant_core::preview::apply("n.md", &source, &[edit], &p.token).unwrap();
        let prefix = conv(&assemble(&bodies[..k]));
        let suffix = conv(&assemble_from(&bodies, k + 1)).trim_start_matches('\u{feff}').to_string();
        prop_assert!(out.starts_with(&prefix), "prefix changed:\n{source:?}\n->\n{out:?}");
        prop_assert!(out.ends_with(&suffix), "suffix changed:\n{source:?}\n->\n{out:?}");
        prop_assert_eq!(out.contains('\r'), crlf);
        if crlf { prop_assert_eq!(out.matches('\n').count(), out.matches("\r\n").count()); }
        prop_assert_eq!(out.starts_with('\u{feff}'), bom);
    }

    /// Replacing one section's body leaves every other section byte-identical.
    #[test]
    fn replace_touches_only_its_section(bodies in doc_parts(), pick in 0usize..8, new in body_line()) {
        let k = pick % bodies.len();
        let source = assemble(&bodies);
        let edit = Edit {
            heading_path: vec![format!("s{k}")],
            operation: Some(Operation::Replace),
            scope: Scope::Section,
            content: Some(format!("{new}\n")),
            ..Edit::default()
        };
        let out = patch_sections(&source, &[edit]).expect("replace on a unique heading succeeds");
        let prefix = assemble(&bodies[..k]);
        let suffix = assemble_from(&bodies, k + 1);
        prop_assert!(out.starts_with(&prefix), "prefix changed:\n{source:?}\n->\n{out:?}");
        prop_assert!(out.ends_with(&suffix), "suffix changed:\n{source:?}\n->\n{out:?}");
        let head = format!("## s{k}\n");
        prop_assert!(out[prefix.len()..].starts_with(&head));
    }

    /// Deleting a section removes exactly its bytes.
    #[test]
    fn delete_removes_only_its_section(bodies in doc_parts(), pick in 0usize..8) {
        let k = pick % bodies.len();
        let source = assemble(&bodies);
        let edit = Edit {
            heading_path: vec![format!("s{k}")],
            operation: Some(Operation::Delete),
            scope: Scope::Section,
            ..Edit::default()
        };
        let out = patch_sections(&source, &[edit]).expect("delete succeeds");
        let prefix = assemble(&bodies[..k]);
        let suffix = assemble_from(&bodies, k + 1);
        prop_assert!(out.starts_with(&prefix));
        prop_assert!(out.ends_with(&suffix));
        let middle = &out[prefix.len()..out.len() - suffix.len()];
        prop_assert!(middle.trim().is_empty(), "bytes of other sections lost or added: {middle:?}");
    }

    /// Setting a key leaves every other frontmatter line and the whole body untouched.
    #[test]
    fn set_property_preserves_other_lines(keys in prop::collection::vec("[a-z]{3,8}", 1..5), body in section_body()) {
        let mut keys = keys; keys.sort(); keys.dedup();
        let fm: String = keys.iter().map(|k| format!("{k}: v-{k}\n")).collect();
        let source = format!("---\n{fm}---\n# T\n\n{body}");
        let out = set_property(&source, "zzz-new", &json!("x")).expect("set succeeds");
        for k in &keys {
            let want = format!("{k}: v-{k}\n");
            prop_assert!(out.contains(&want), "lost line {want:?} in {out:?}");
        }
        let tail = format!("---\n# T\n\n{body}");
        prop_assert!(out.ends_with(&tail));
    }

    /// Removing an absent key is the identity; removing a present key drops only that line.
    #[test]
    fn remove_property_drops_only_its_line(keys in prop::collection::vec("[a-z]{3,8}", 2..5), body in section_body()) {
        let mut keys = keys; keys.sort(); keys.dedup();
        prop_assume!(keys.len() >= 2);
        let fm = |ks: &[String]| -> String { ks.iter().map(|k| format!("{k}: v-{k}\n")).collect() };
        let source = format!("---\n{}---\n# T\n\n{body}", fm(&keys));
        prop_assert_eq!(&remove_property(&source, "absent-key-0").unwrap(), &source);
        let out = remove_property(&source, &keys[0]).unwrap();
        prop_assert_eq!(out, format!("---\n{}---\n# T\n\n{body}", fm(&keys[1..])));
    }
}

fn assemble_from(bodies: &[String], from: usize) -> String {
    bodies
        .iter()
        .enumerate()
        .skip(from)
        .map(|(i, b)| format!("## s{i}\n\n{b}"))
        .collect()
}
