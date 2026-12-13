mod common;

use common::{Format, Repo};
use predicates::str::contains;

/// Run a real deletion or a dry run with `--remote origin`, and check the
/// result for both.  `deleted` is the expected result of a real run.
fn assert_both(setup: impl Fn() -> Repo, branch: &str, deleted: bool, message: &str) {
    for dry_run in [true, false] {
        let repo = setup();
        let had_local = repo.has_branch(branch);
        let mut cmd = repo.bin();
        cmd.args(["--remote", "origin"]);
        if dry_run {
            cmd.arg("--dry-run");
        }
        let assert = cmd.arg(branch).assert();
        let assert = if deleted {
            assert.success().stdout(contains(message))
        } else {
            assert.failure().stderr(contains(message))
        };
        if dry_run && deleted {
            assert.stdout(contains("dry run: would delete"));
        }
        let expect_exists = dry_run || !deleted;
        assert_eq!(
            repo.remote_has_branch(branch),
            expect_exists,
            "dry_run={dry_run}: remote branch existence"
        );
        assert_eq!(
            repo.has_branch(branch),
            had_local,
            "dry_run={dry_run}: remote mode must not touch the local branch"
        );
    }
}

/// `feature` pushed, then squash-merged into `default` on the remote.
fn squash_scenario(default: &str, format: Format) -> Repo {
    let repo = Repo::with_remote_and_format(default, format);
    repo.feature_branch(default, "feature");
    repo.git(&["push", "--quiet", "origin", "feature"]);
    repo.commit("before.txt", "x\n", "Unrelated before the squash");
    repo.squash_merge("feature");
    repo.commit("after.txt", "y\n", "Unrelated after the squash");
    repo.git(&["push", "--quiet", "origin", default]);
    repo
}

#[test]
fn missing_remote_is_an_error() {
    let repo = Repo::new("main");
    repo.bin()
        .args(["--remote", "origin", "feature"])
        .assert()
        .failure()
        .stderr(contains("remote 'origin' does not exist"));
}

#[test]
fn missing_remote_branch_is_an_error() {
    let repo = Repo::with_remote("main");
    // A local branch of that name does not count.
    repo.git(&["branch", "feature"]);
    for flag in ["-n", "--"] {
        repo.bin()
            .args(["--remote", "origin", flag, "feature"])
            .assert()
            .failure()
            .stderr(contains("branch 'feature' not found on remote 'origin'"));
    }
}

#[test]
fn branch_deleted_on_remote_by_someone_else_is_an_error() {
    // The fetch prunes the stale remote-tracking ref first.
    let repo = Repo::with_remote("main");
    repo.git(&["push", "--quiet", "origin", "main:feature"]);
    repo.git(&["fetch", "--quiet", "origin"]);
    common::git(repo.remote(), &["branch", "-D", "feature"]);
    repo.bin()
        .args(["--remote", "origin", "feature"])
        .assert()
        .failure()
        .stderr(contains("not found on remote"));
}

#[test]
fn regular_merged_remote_branch_is_deleted() {
    assert_both(
        || {
            let repo = Repo::with_remote("main");
            repo.feature_branch("main", "feature");
            repo.git(&["push", "--quiet", "origin", "feature"]);
            repo.git(&["merge", "--quiet", "--no-ff", "-m", "Merge", "feature"]);
            repo.git(&["push", "--quiet", "origin", "main"]);
            repo
        },
        "feature",
        true,
        "(merged into origin/main)",
    );
}

#[test]
fn squash_merged_remote_branch_is_deleted() {
    assert_both(
        || squash_scenario("main", Format::Default),
        "feature",
        true,
        "(squash-merged into origin/main)",
    );
}

#[test]
fn squash_merged_remote_branch_is_deleted_in_sha256_repo() {
    assert_both(
        || squash_scenario("main", Format::Sha256),
        "feature",
        true,
        "(squash-merged into origin/main)",
    );
}

#[test]
fn squash_merged_remote_branch_is_deleted_in_sha256_reftable_repo() {
    if !Format::Sha256Reftable.check_supported() {
        return;
    }
    assert_both(
        || squash_scenario("main", Format::Sha256Reftable),
        "feature",
        true,
        "(squash-merged into origin/main)",
    );
}

#[test]
fn non_default_default_branch_name_is_found() {
    assert_both(
        || squash_scenario("trunk", Format::Default),
        "feature",
        true,
        "(squash-merged into origin/trunk)",
    );
}

#[test]
fn dry_run_names_the_command() {
    let repo = squash_scenario("main", Format::Default);
    repo.bin()
        .args(["--remote", "origin", "-n", "feature"])
        .assert()
        .success()
        .stdout(contains("git push origin --delete refs/heads/feature"));
}

#[test]
fn unmerged_remote_branch_is_refused() {
    assert_both(
        || {
            let repo = Repo::with_remote("main");
            repo.feature_branch("main", "feature");
            repo.git(&["push", "--quiet", "origin", "feature"]);
            repo
        },
        "feature",
        false,
        "is not merged into origin/main",
    );
}

#[test]
fn merge_that_is_only_local_does_not_count() {
    // HEAD has the squash, but the remote's default branch does not.
    assert_both(
        || {
            let repo = Repo::with_remote("main");
            repo.feature_branch("main", "feature");
            repo.git(&["push", "--quiet", "origin", "feature"]);
            repo.squash_merge("feature");
            repo
        },
        "feature",
        false,
        "is not merged into origin/main",
    );
}

#[test]
fn check_uses_remote_branch_not_local_branch() {
    // The local branch has an unpushed commit, so it looks unmerged, but
    // what is on the remote was squash-merged.
    assert_both(
        || {
            let repo = squash_scenario("main", Format::Default);
            repo.checkout("feature");
            repo.commit("feature.txt", "local only\n", "Unpushed");
            repo.checkout("main");
            repo
        },
        "feature",
        true,
        "(squash-merged into origin/main)",
    );
}

#[test]
fn remote_branch_with_commits_after_the_squash_is_refused() {
    assert_both(
        || {
            let repo = squash_scenario("main", Format::Default);
            repo.checkout("feature");
            repo.commit("feature.txt", "one\ntwo\nlate\n", "Late work");
            repo.git(&["push", "--quiet", "origin", "feature"]);
            repo.checkout("main");
            repo
        },
        "feature",
        false,
        "is not merged into origin/main",
    );
}

#[test]
fn remote_default_branch_is_refused() {
    assert_both(
        || Repo::with_remote("main"),
        "main",
        false,
        "'main' is the default branch of remote 'origin'",
    );
}

#[test]
fn merge_on_remote_by_someone_else_is_seen_after_fetch() {
    // Another clone squash-merges and pushes.  The local clone has not
    // fetched; the tool must fetch to see it.
    assert_both(
        || {
            let repo = Repo::with_remote("main");
            repo.feature_branch("main", "feature");
            repo.git(&["push", "--quiet", "origin", "feature"]);
            let other = repo.work.with_file_name("other-clone");
            common::git(
                repo.work.parent().unwrap(),
                &[
                    "clone",
                    "--quiet",
                    repo.remote().to_str().unwrap(),
                    other.to_str().unwrap(),
                ],
            );
            common::git(&other, &["merge", "--quiet", "--squash", "origin/feature"]);
            common::git(&other, &["commit", "--quiet", "-m", "Squash feature"]);
            common::git(&other, &["push", "--quiet", "origin", "main"]);
            repo
        },
        "feature",
        true,
        "(squash-merged into origin/main)",
    );
}
