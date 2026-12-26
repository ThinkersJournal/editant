// SPDX-License-Identifier: MIT
//! Environment-variable settings, checked through the real program: the test
//! code forbids `unsafe`, so it cannot set a variable in its own process, and a
//! child process gets its environment explicitly instead.

use std::process::{Command, Output, Stdio};

/// Run `editant-server --stdio` on a throwaway vault with one extra variable
/// set. Standard input is closed, so a run that gets past configuration ends at once.
fn run_with(var: &str, value: &str) -> Output {
    let dir = tempfile::tempdir().unwrap();
    Command::new(env!("CARGO_BIN_EXE_editant-server"))
        .args(["--stdio", "--vault"])
        .arg(dir.path())
        .env(var, value)
        .stdin(Stdio::null())
        .output()
        .expect("the program starts")
}

fn stderr_of(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn an_unknown_log_format_is_refused_at_start() {
    let out = run_with("MD_LOG_FORMAT", "xml");
    let err = stderr_of(&out);
    assert!(!out.status.success(), "{err}");
    assert!(err.contains("MD_LOG_FORMAT must be"), "{err}");
}

#[test]
fn a_known_log_format_is_not_an_error_in_the_configuration() {
    for value in ["json", "text", ""] {
        let err = stderr_of(&run_with("MD_LOG_FORMAT", value));
        assert!(!err.contains("MD_LOG_FORMAT must be"), "{value:?}: {err}");
    }
}

#[test]
fn an_unknown_transport_in_the_environment_is_refused_and_a_blank_one_is_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let run = |value: &str| {
        Command::new(env!("CARGO_BIN_EXE_editant-server"))
            .args(["--stdio", "--vault"])
            .arg(dir.path())
            .env("MD_TRANSPORT", value)
            .stdin(Stdio::null())
            .output()
            .expect("the program starts")
    };
    let bad = run("carrier-pigeon");
    let err = stderr_of(&bad);
    assert!(!bad.status.success(), "{err}");
    assert!(err.contains("MD_TRANSPORT must be"), "{err}");

    let blank = stderr_of(&run("  "));
    assert!(!blank.contains("MD_TRANSPORT must be"), "{blank}");
}
