// SPDX-License-Identifier: MIT
//! The licence files and the upstream notice are copied into each crate directory (cargo packages only what is
//! inside it). The copies must stay identical to the workspace root's.

use std::path::Path;

#[test]
fn crate_copies_of_the_licence_files_and_the_upstream_notice_match_the_root() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = here.join("../..");
    if !root.join("LICENSE-MIT").exists() {
        return; // a packaged copy of the crate: the workspace root is not there
    }
    for name in ["LICENSE-MIT", "LICENSE-APACHE", "THIRD-PARTY.md"] {
        for krate in ["editant-core", "editant-server"] {
            let a = std::fs::read(root.join(name)).unwrap();
            let b = std::fs::read(root.join("crates").join(krate).join(name))
                .unwrap_or_else(|e| panic!("crates/{krate}/{name}: {e}"));
            assert_eq!(a, b, "crates/{krate}/{name} differs from {name}");
        }
    }
}
