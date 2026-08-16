//! §1.2: timing is collected always, reported only when MANIFOLD_TIMING
//! is set, and never changes stdout. These run the real binary because
//! the behaviour under test is process-level (stdout vs stderr, an
//! environment variable), not something a unit test inside main can see.

use std::io::Write;
use std::process::{Command, Stdio};

fn run(timing: bool) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_manifold-cli"));
    command.arg("alpha");
    if timing {
        command.env("MANIFOLD_TIMING", "1");
    } else {
        command.env_remove("MANIFOLD_TIMING");
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = command.spawn().expect("failed to start manifold-cli");
    child
        .stdin
        .as_mut()
        .expect("stdin was piped")
        .write_all(b"alpha\nbeta\n")
        .expect("failed to write to manifold-cli's stdin");

    child
        .wait_with_output()
        .expect("failed to wait on manifold-cli")
}

#[test]
fn timing_unset_leaves_stderr_empty_and_stdout_unchanged() {
    let output = run(false);
    assert!(
        output.stderr.is_empty(),
        "stderr should be empty with MANIFOLD_TIMING unset, got: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), "\u{f105} alpha\n");
}

#[test]
fn timing_set_reports_one_line_with_the_expected_fields() {
    let output = run(true);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "\u{f105} alpha\n",
        "MANIFOLD_TIMING must not change stdout"
    );

    let stderr = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(lines.len(), 1, "expected exactly one line, got: {stderr:?}");

    let line = lines[0];
    assert!(line.starts_with("manifold_timing "));
    for field in [
        "core_construct_us=",
        "provider_search_us=",
        "cardspec_build_us=",
        "frontend_render_us=",
        "total_us=",
    ] {
        assert!(line.contains(field), "missing field `{field}` in: {line}");
    }
}
