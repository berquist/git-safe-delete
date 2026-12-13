//! `--into` and the `safe-delete.into` config: check against a branch of
//! another remote, as in a fork whose work is merged into `upstream/devel`.

mod common;

use common::Repo;
use predicates::str::contains;

/// A fork: `origin` has `main` and `feature`.  `upstream` has `devel`, into
/// which `feature` was squash-merged after an unrelated commit.  The local
/// `upstream/devel` ref is stale: only a fetch shows the squash.
fn fork() -> Repo {
    let repo = Repo::with_remote("main");
    repo.feature_branch("main", "feature");
    repo.git(&["push", "--quiet", "origin", "feature"]);
    repo.new_branch("devel");
    let upstream = repo.add_bare_remote("upstream", "devel");
    repo.commit("other.txt", "other\n", "Unrelated upstream work");
    repo.squash_merge("feature");
    // Push to the path, not to the remote name, so that the local
    // `upstream/devel` ref does not change.
    repo.git(&["push", "--quiet", upstream.to_str().unwrap(), "devel"]);
    repo.checkout("main");
    repo.git(&["branch", "--quiet", "--delete", "--force", "devel"]);
    repo
}

#[test]
fn remote_branch_merged_into_other_remote_is_deleted() {
    let repo = fork();
    repo.bin()
        .args(["--remote", "origin", "--into", "upstream/devel", "feature"])
        .assert()
        .success()
        .stdout(contains(
            "deleted branch 'feature' on remote 'origin' (squash-merged into upstream/devel)",
        ));
    assert!(!repo.remote_has_branch("feature"));
}

#[test]
fn without_into_the_fork_default_branch_is_used() {
    let repo = fork();
    repo.bin()
        .args(["--remote", "origin", "feature"])
        .assert()
        .failure()
        .stderr(contains("is not merged into origin/main"));
    assert!(repo.remote_has_branch("feature"));
}

#[test]
fn into_dry_run_deletes_nothing() {
    let repo = fork();
    repo.bin()
        .args(["-n", "--remote", "origin", "--into", "upstream/devel", "feature"])
        .assert()
        .success()
        .stdout(contains(
            "dry run: would delete branch 'feature' on remote 'origin' (squash-merged into upstream/devel): git push origin --delete refs/heads/feature",
        ));
    assert!(repo.remote_has_branch("feature"));
}

#[test]
fn into_comes_from_the_config() {
    let repo = fork();
    repo.git(&["config", "safe-delete.into", "upstream/devel"]);
    repo.bin()
        .args(["-n", "--remote", "origin", "feature"])
        .assert()
        .success()
        .stdout(contains("(squash-merged into upstream/devel)"));
}

#[test]
fn into_option_overrides_the_config() {
    let repo = fork();
    repo.git(&["config", "safe-delete.into", "upstream/devel"]);
    repo.bin()
        .args([
            "-n",
            "--remote",
            "origin",
            "--into",
            "origin/main",
            "feature",
        ])
        .assert()
        .failure()
        .stderr(contains("is not merged into origin/main"));
}

#[test]
fn empty_config_value_means_not_set() {
    let repo = fork();
    repo.git(&["config", "safe-delete.into", ""]);
    repo.bin()
        .args(["-n", "--remote", "origin", "feature"])
        .assert()
        .failure()
        .stderr(contains("is not merged into origin/main"));
}

#[test]
fn local_branch_merged_into_other_remote_is_force_deleted() {
    // `feature` is not merged into HEAD (main), so `git branch -d` would
    // refuse it.  The check against upstream/devel is the proof.
    let repo = fork();
    repo.bin()
        .args(["-n", "--into", "upstream/devel", "feature"])
        .assert()
        .success()
        .stdout(contains(
            "(squash-merged into upstream/devel): git branch -D feature",
        ));
    repo.bin()
        .args(["--into", "upstream/devel", "feature"])
        .assert()
        .success();
    assert!(!repo.has_branch("feature"));
}

#[test]
fn regular_merge_into_local_branch_is_force_deleted() {
    let repo = Repo::new("main");
    repo.feature_branch("main", "feature");
    repo.git(&["branch", "devel", "feature"]);
    repo.bin()
        .args(["-n", "--into", "devel", "feature"])
        .assert()
        .success()
        .stdout(contains("(merged into devel): git branch -D feature"));
}

#[test]
fn into_head_is_the_default_check() {
    let repo = Repo::new("main");
    repo.feature_branch("main", "feature");
    repo.git(&["merge", "--quiet", "--ff-only", "feature"]);
    repo.git(&["config", "safe-delete.into", "devel"]);
    repo.bin()
        .args(["-n", "--into", "HEAD", "feature"])
        .assert()
        .success()
        .stdout(contains("(merged into HEAD): git branch -d feature"));
}

#[test]
fn branch_cannot_be_its_own_target() {
    let repo = fork();
    repo.bin()
        .args(["-n", "--into", "feature", "feature"])
        .assert()
        .failure()
        .stderr(contains("is the branch to check against"));
    repo.bin()
        .args([
            "-n",
            "--remote",
            "origin",
            "--into",
            "origin/feature",
            "feature",
        ])
        .assert()
        .failure()
        .stderr(contains("is the branch to check against"));
    assert!(repo.has_branch("feature"));
    assert!(repo.remote_has_branch("feature"));
}

#[test]
fn default_branch_is_refused_also_with_into() {
    let repo = fork();
    repo.bin()
        .args([
            "-n",
            "--remote",
            "origin",
            "--into",
            "upstream/devel",
            "main",
        ])
        .assert()
        .failure()
        .stderr(contains("'main' is the default branch of remote 'origin'"));
}

#[test]
fn missing_target_is_an_error() {
    let repo = fork();
    repo.bin()
        .args(["-n", "--into", "upstream/nope", "feature"])
        .assert()
        .failure()
        .stderr(contains("'upstream/nope' not found"));
    // Not a remote, so a local branch, which does not exist.
    repo.bin()
        .args(["-n", "--into", "fork/devel", "feature"])
        .assert()
        .failure()
        .stderr(contains("'fork/devel' not found"));
    repo.bin()
        .args(["-n", "--into", "bad..name", "feature"])
        .assert()
        .failure()
        .stderr(contains(
            "is not <remote>/<branch>, a local branch, or HEAD",
        ));
}

#[test]
fn git_remote_runs_once() {
    let repo = fork();
    let dir = repo.work.to_str().unwrap();
    let out = repo
        .bin()
        .args([
            "-v",
            "-n",
            "--remote",
            "origin",
            "--into",
            "upstream/devel",
            "feature",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let stderr = String::from_utf8(out.stderr).unwrap();
    let line = format!("+ git -C {dir} remote");
    assert_eq!(stderr.lines().filter(|l| *l == line).count(), 1, "{stderr}");
}
