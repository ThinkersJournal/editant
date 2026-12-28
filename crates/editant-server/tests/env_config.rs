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

/// Run `editant-server --stdio` with no `--vault`, and the named variables set.
fn run_without_vault_flag(vars: &[(&str, &std::path::Path)], flags: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_editant-server"));
    cmd.arg("--stdio")
        .env_remove("MD_VAULT")
        .env_remove("MD_READ_ONLY");
    for (var, value) in vars {
        cmd.env(var, value);
    }
    for (var, value) in flags {
        cmd.env(var, value);
    }
    cmd.stdin(Stdio::null())
        .output()
        .expect("the program starts")
}

#[test]
fn the_vault_comes_from_md_vault_when_there_is_no_flag_and_is_required_otherwise() {
    let dir = tempfile::tempdir().unwrap();
    let none = run_without_vault_flag(&[], &[]);
    let err = stderr_of(&none);
    assert!(!none.status.success(), "{err}");
    assert!(
        err.contains("--vault"),
        "the usage error names the flag: {err}"
    );

    let set = run_without_vault_flag(&[("MD_VAULT", dir.path())], &[]);
    let err = stderr_of(&set);
    assert!(
        err.contains("connection closed"),
        "with MD_VAULT the program got as far as waiting for a client: {err}"
    );
}

#[test]
fn md_read_only_in_the_environment_is_read_and_refused_when_unknown() {
    let dir = tempfile::tempdir().unwrap();
    let on = stderr_of(&run_without_vault_flag(
        &[("MD_VAULT", dir.path())],
        &[("MD_READ_ONLY", "1")],
    ));
    assert!(on.contains("connection closed"), "{on}");
    let bad = run_without_vault_flag(&[("MD_VAULT", dir.path())], &[("MD_READ_ONLY", "perhaps")]);
    let err = stderr_of(&bad);
    assert!(!bad.status.success(), "{err}");
    assert!(err.contains("MD_READ_ONLY must be"), "{err}");
}

#[test]
fn under_stdio_a_log_line_goes_to_standard_error_and_standard_output_stays_empty() {
    // An intro note that is not in the vault makes the program log a warning at
    // start. Standard output belongs to the protocol, so the warning must be on
    // standard error and nothing may be on standard output.
    let out = run_with("MD_INTRO_NOTE", "no-such-note.md");
    assert!(
        out.stdout.is_empty(),
        "stdout: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let err = stderr_of(&out);
    assert!(err.contains("does not exist in the vault"), "{err}");
}

#[test]
fn the_http_address_from_the_environment_is_where_the_server_listens() {
    use std::net::{SocketAddr, TcpListener, TcpStream};
    use std::time::{Duration, Instant};
    // A free loopback port: bind port 0, note it, release it.
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_editant-server"))
        .args(["--http", "--vault"])
        .arg(dir.path())
        .env("MD_HTTP_ADDR", format!("127.0.0.1:{port}"))
        .env_remove("MD_HTTP_TOKEN")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("the program starts");
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut listening = false;
    while Instant::now() < deadline {
        if TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok() {
            listening = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    child.kill().ok();
    child.wait().ok();
    assert!(listening, "nothing listened on {addr}");
}
