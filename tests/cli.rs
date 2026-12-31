//! Runs the `saturn` binary without hardware.
//!
//! Every run names a port that does not exist, so no real DataLink is ever
//! opened.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

const PORT: &str = "/nonexistent/saturn-port";

fn saturn(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_saturn"))
        .args(["--port", PORT])
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("the binary runs")
}

#[track_caller]
fn outcome(args: &[&str]) -> (i32, String, String) {
    let output = saturn(args);
    let text = |bytes| String::from_utf8(bytes).expect("UTF-8 output");
    (
        output.status.code().expect("an exit code"),
        text(output.stdout),
        text(output.stderr),
    )
}

/// Expects a failure whose message holds every one of `parts`, and that was
/// reached without trying the port.
#[track_caller]
fn refused(args: &[&str], parts: &[&str]) {
    let (code, stdout, stderr) = outcome(args);
    assert_eq!(code, 1, "{stderr}");
    assert_eq!(stdout, "");
    assert!(stderr.starts_with("error: "), "{stderr}");
    for part in parts {
        assert!(stderr.contains(part), "{part:?} is not in {stderr}");
    }
    assert!(!stderr.contains(PORT), "{stderr}");
}

#[track_caller]
fn usage_error(args: &[&str], part: &str) {
    let (code, stdout, stderr) = outcome(args);
    assert_eq!(code, 2, "{stderr}");
    assert_eq!(stdout, "");
    assert!(stderr.contains(part), "{part:?} is not in {stderr}");
}

/// Expects the arguments and files to be accepted, so that the port is tried.
#[track_caller]
fn reaches_the_port(args: &[&str]) {
    let (code, stdout, stderr) = outcome(args);
    assert_eq!(code, 1, "{stderr}");
    assert_eq!(stdout, "");
    let start = format!("error: cannot open {PORT}: ");
    assert!(stderr.starts_with(&start), "{stderr}");
}

/// An empty directory for one test.
fn scratch(name: &str) -> PathBuf {
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(&directory).unwrap();
    directory
}

fn file(directory: &std::path::Path, name: &str, contents: &[u8]) -> String {
    let path = directory.join(name);
    fs::write(&path, contents).unwrap();
    path.to_str().expect("a UTF-8 path").to_owned()
}

#[test]
fn help_describes_every_command() {
    let (code, stdout, stderr) = outcome(&["--help"]);
    assert_eq!((code, stderr.as_str()), (0, ""));
    for command in ["find", "read", "write", "run", "test"] {
        let described = stdout.lines().any(|line| {
            line.strip_prefix("  ")
                .and_then(|line| line.strip_prefix(command))
                .is_some_and(|rest| rest.starts_with(' ') && !rest.trim().is_empty())
        });
        assert!(described, "{command} is not described in {stdout}");
    }
    assert!(stdout.contains("--port"), "{stdout}");
}

#[test]
fn wrong_usage_exits_with_2() {
    usage_error(&[], "Usage");
    usage_error(&["erase"], "erase");
    usage_error(&["read", "0"], "<COUNT>");
    usage_error(&["write", "0x06014000"], "<FILE>");
    usage_error(&["test", "again"], "again");
}

#[test]
fn a_bad_number_is_named() {
    for bad in ["0xZZ", "12g", "0x", "", "+4", "1_000", "a0", "0x100000000"] {
        usage_error(&["read", bad, "4"], "number");
    }
    usage_error(&["read", "0", "four"], "number");
    usage_error(&["write", "0x6O14000", "file"], "number");
    usage_error(&["run", "6014000h", "file"], "number");
}

#[test]
fn numbers_are_hexadecimal_with_0x_or_decimal() {
    for address in ["0x06000000", "0X06000000", "100663296"] {
        reaches_the_port(&["read", address, "0x10"]);
    }
    // 0x02000000 is hidden, however it is written.
    refused(&["read", "33554432", "4"], &["0x02000000-0x03FFFFFF"]);
}

#[test]
fn a_refused_address_is_reported_before_anything_else() {
    refused(&["read", "0x02000000", "4"], &["hides", "docs/datalink.md"]);
    refused(&["read", "0x01FFFFFF", "2"], &["hides"]);
    // The input file does not have to exist for the address to be refused.
    refused(&["write", "0x02000000", "/nonexistent/in"], &["cartridge"]);
    refused(
        &["write", "0x00180000", "/nonexistent/in"],
        &["save memory"],
    );
    refused(
        &["run", "0x05E00000", "/nonexistent/in"],
        &["VDP2 video RAM"],
    );
    refused(&["run", "0x06014001", "/nonexistent/in"], &["odd"]);
}

#[test]
fn a_file_that_runs_out_of_the_allowed_range_is_refused_as_a_whole() {
    let directory = scratch("runs_out");
    let two = file(&directory, "two.bin", &[0, 9]);
    refused(&["write", "0x060FFFFF", &two], &["0x06100000"]);
    reaches_the_port(&["write", "0x060FFFFE", &two]);

    let four = file(&directory, "four.bin", &[0, 9, 0, 9]);
    refused(
        &["run", "0x060FFFFE", &four],
        &["a program cannot be loaded at 0x06100000"],
    );
    reaches_the_port(&["run", "0x060FFFFC", &four]);
}

#[test]
fn a_missing_input_file_is_named() {
    for command in ["write", "run"] {
        refused(
            &[command, "0x06014000", "/nonexistent/in"],
            &["cannot read /nonexistent/in"],
        );
    }
}

#[test]
fn an_empty_input_file_is_named() {
    let directory = scratch("empty");
    let empty = file(&directory, "empty.bin", &[]);
    for command in ["write", "run"] {
        refused(&[command, "0x06014000", &empty], &[&empty, "is empty"]);
    }
}

#[test]
fn a_count_of_zero_is_refused() {
    refused(&["read", "0", "0"], &["count is zero"]);
    refused(&["read", "0", "0x0"], &["count is zero"]);
}

#[test]
fn a_port_that_cannot_be_opened_is_named() {
    let directory = scratch("port");
    let program = file(&directory, "program.bin", &[0, 9]);
    reaches_the_port(&["read", "0", "4"]);
    reaches_the_port(&["write", "0x06014000", &program]);
    reaches_the_port(&["run", "0x06014000", &program]);
    reaches_the_port(&["test"]);
}

#[test]
fn a_failed_read_creates_no_output() {
    let directory = scratch("no_output");
    let output = directory.join("sub/dump.bin");
    reaches_the_port(&["read", "0", "4", "-o", output.to_str().unwrap()]);
    assert_eq!(fs::read_dir(&directory).unwrap().count(), 0);

    let existing = file(&directory, "old.bin", b"old");
    reaches_the_port(&["read", "0", "4", "-o", &existing]);
    assert_eq!(fs::read(&existing).unwrap(), b"old");
}

#[test]
fn find_prints_a_named_port_as_it_is() {
    let (code, stdout, stderr) = outcome(&["find"]);
    assert_eq!(
        (code, stdout, stderr),
        (0, format!("{PORT}\n"), String::new())
    );
}

#[test]
fn a_closed_standard_output_does_not_panic() {
    for args in [&["find"][..], &["--help"]] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_saturn"))
            .args(["--port", PORT])
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        drop(child.stdout.take());
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{:?}", output.status);
        assert_eq!(String::from_utf8_lossy(&output.stderr), "");
    }
}
