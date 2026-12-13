//! The hidden `--man-page` flag.

use assert_cmd::Command;
use predicates::{prelude::PredicateBooleanExt, str::contains};

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_git-safe-delete"))
}

#[test]
fn man_page_is_roff_for_git_help() {
    // `git help safe-delete` looks for the page git-safe-delete(1).
    bin()
        .arg("--man-page")
        .assert()
        .success()
        .stdout(contains(".TH git-safe-delete 1"))
        .stdout(contains(r"\-\-remote"))
        .stdout(contains(r"\-\-dry\-run"))
        .stdout(contains("man-page").not());
}

#[test]
fn man_page_flag_is_hidden_from_help() {
    bin()
        .arg("--help")
        .assert()
        .success()
        .stdout(contains("<BRANCH>"))
        .stdout(contains("man-page").not());
}

#[test]
fn man_page_flag_works_only_alone() {
    bin()
        .args(["--man-page", "feature"])
        .assert()
        .failure()
        .stderr(contains("unexpected argument '--man-page'"));
}
