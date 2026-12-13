//! `--verbose` prints each git command to stderr before it runs.

mod common;

use common::Repo;
use predicates::{prelude::PredicateBooleanExt, str::contains};

/// `feature` squash-merged into `main`.
fn squash_merged() -> Repo {
    let repo = Repo::new("main");
    repo.feature_branch("main", "feature");
    repo.squash_merge("feature");
    repo
}

#[test]
fn verbose_prints_each_git_command() {
    let repo = squash_merged();
    let dir = repo.work.to_str().unwrap();
    repo.bin()
        .args(["--verbose", "feature"])
        .assert()
        .success()
        .stdout(contains("deleted branch 'feature'"))
        .stdout(contains("+ ").not())
        .stderr(contains(format!(
            "+ git -C {dir} merge-base --is-ancestor refs/heads/feature HEAD\n"
        )))
        .stderr(contains(
            "+ GIT_AUTHOR_NAME=git-safe-delete GIT_AUTHOR_EMAIL=git-safe-delete@localhost",
        ))
        .stderr(contains(format!("+ git -C {dir} branch -D feature\n")));
    assert!(!repo.has_branch("feature"));
}

#[test]
fn verbose_dry_run_prints_no_delete_command() {
    let repo = squash_merged();
    repo.bin()
        .args(["-v", "-n", "feature"])
        .assert()
        .success()
        .stderr(contains("+ git -C"))
        .stderr(contains(" branch -D ").not());
    assert!(repo.has_branch("feature"));
}

#[test]
fn verbose_remote_prints_fetch_and_push() {
    let repo = Repo::with_remote("main");
    repo.feature_branch("main", "feature");
    repo.git(&["push", "--quiet", "origin", "feature"]);
    repo.git(&["merge", "--quiet", "--ff-only", "feature"]);
    repo.git(&["push", "--quiet", "origin", "main"]);
    repo.bin()
        .args(["-v", "--remote", "origin", "feature"])
        .assert()
        .success()
        .stderr(contains(" fetch --prune origin\n"))
        .stderr(contains(" push origin --delete refs/heads/feature\n"));
    assert!(!repo.remote_has_branch("feature"));
}

#[test]
fn quiet_without_verbose() {
    let repo = squash_merged();
    repo.bin()
        .arg("feature")
        .assert()
        .success()
        .stderr(contains("+ ").not());
}
