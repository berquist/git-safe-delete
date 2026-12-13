mod common;

use common::{Format, Repo};
use predicates::str::contains;

/// Run a real deletion or a dry run, and check the result for both.
/// `deleted` is the expected result of a real run.
fn assert_both(setup: impl Fn() -> Repo, branch: &str, deleted: bool, message: &str) {
    for dry_run in [true, false] {
        let repo = setup();
        let mut cmd = repo.bin();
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
            repo.has_branch(branch),
            expect_exists,
            "dry_run={dry_run}: branch existence"
        );
    }
}

#[test]
fn missing_branch_is_an_error() {
    let repo = Repo::new("main");
    repo.bin()
        .arg("nope")
        .assert()
        .failure()
        .stderr(contains("branch 'nope' not found"));
    repo.bin().args(["-n", "nope"]).assert().failure();
}

#[test]
fn invalid_branch_name_is_an_error() {
    let repo = Repo::new("main");
    repo.bin()
        .arg("bad..name")
        .assert()
        .failure()
        .stderr(contains("not a valid branch name"));
}

#[test]
fn fast_forward_merged_branch_is_deleted() {
    assert_both(
        || {
            let repo = Repo::new("main");
            repo.feature_branch("main", "feature");
            repo.git(&["merge", "--quiet", "--ff-only", "feature"]);
            repo
        },
        "feature",
        true,
        "(merged into HEAD)",
    );
}

#[test]
fn regular_merged_branch_is_deleted() {
    assert_both(
        || {
            let repo = Repo::new("main");
            repo.feature_branch("main", "feature");
            repo.commit("other.txt", "x\n", "Unrelated on main");
            repo.git(&["merge", "--quiet", "--no-ff", "-m", "Merge", "feature"]);
            repo
        },
        "feature",
        true,
        "(merged into HEAD)",
    );
}

fn squash_scenario(format: Format) -> Repo {
    let repo = Repo::new_with_format("main", format);
    repo.feature_branch("main", "feature");
    repo.commit("before.txt", "x\n", "Unrelated before the squash");
    repo.squash_merge("feature");
    repo.commit("after.txt", "y\n", "Unrelated after the squash");
    repo
}

#[test]
fn squash_merged_branch_is_deleted() {
    assert_both(
        || squash_scenario(Format::Default),
        "feature",
        true,
        "(squash-merged into HEAD)",
    );
}

#[test]
fn squash_merged_branch_is_deleted_in_sha256_repo() {
    assert_both(
        || squash_scenario(Format::Sha256),
        "feature",
        true,
        "(squash-merged into HEAD)",
    );
}

#[test]
fn squash_merged_branch_is_deleted_in_sha256_reftable_repo() {
    if !Format::Sha256Reftable.check_supported() {
        return;
    }
    assert_both(
        || squash_scenario(Format::Sha256Reftable),
        "feature",
        true,
        "(squash-merged into HEAD)",
    );
}

#[test]
fn dry_run_names_the_command() {
    let repo = squash_scenario(Format::Default);
    repo.bin()
        .args(["-n", "feature"])
        .assert()
        .success()
        .stdout(contains("git branch -D feature"));
}

#[test]
fn squash_merged_branch_with_main_merged_in_is_deleted() {
    // The branch takes in main once, then is squash-merged.
    assert_both(
        || {
            let repo = Repo::new("main");
            repo.feature_branch("main", "feature");
            repo.commit("main.txt", "m\n", "Main moves on");
            repo.checkout("feature");
            repo.git(&["merge", "--quiet", "--no-ff", "-m", "Take main", "main"]);
            repo.commit("feature.txt", "one\ntwo\nthree\n", "Feature part 3");
            repo.checkout("main");
            repo.squash_merge("feature");
            repo
        },
        "feature",
        true,
        "(squash-merged into HEAD)",
    );
}

#[test]
fn unmerged_branch_is_refused() {
    assert_both(
        || {
            let repo = Repo::new("main");
            repo.feature_branch("main", "feature");
            repo.commit("other.txt", "x\n", "Unrelated on main");
            repo
        },
        "feature",
        false,
        "is not merged into HEAD",
    );
}

#[test]
fn branch_with_commits_after_the_squash_is_refused() {
    assert_both(
        || {
            let repo = squash_scenario(Format::Default);
            repo.checkout("feature");
            repo.commit("feature.txt", "one\ntwo\nlate\n", "Late work");
            repo.checkout("main");
            repo
        },
        "feature",
        false,
        "is not merged into HEAD",
    );
}

#[test]
fn partly_squashed_branch_is_refused() {
    assert_both(
        || {
            let repo = Repo::new("main");
            repo.feature_branch("main", "feature");
            // Only the first part reaches main.
            repo.commit("feature.txt", "one\n", "Part of the feature");
            repo
        },
        "feature",
        false,
        "is not merged into HEAD",
    );
}

#[test]
fn branch_whose_changes_cancel_out_is_refused() {
    assert_both(
        || {
            let repo = Repo::new("main");
            repo.new_branch("feature");
            repo.commit("README", "changed\n", "Change");
            repo.commit("README", "hello\n", "Change back");
            repo.checkout("main");
            repo.commit("other.txt", "x\n", "Unrelated on main");
            repo
        },
        "feature",
        false,
        "is not merged into HEAD",
    );
}

#[test]
fn checked_out_branch_is_refused() {
    assert_both(
        || Repo::new("main"),
        "main",
        false,
        "branch 'main' is checked out at",
    );
}

#[test]
fn branch_checked_out_in_other_worktree_is_refused() {
    let repo = Repo::new("main");
    repo.feature_branch("main", "feature");
    repo.git(&["merge", "--quiet", "--ff-only", "feature"]);
    let other = repo.work.with_file_name("other-worktree");
    repo.git(&[
        "worktree",
        "add",
        "--quiet",
        other.to_str().unwrap(),
        "feature",
    ]);
    for flag in ["-n", "--"] {
        repo.bin()
            .args([flag, "feature"])
            .assert()
            .failure()
            .stderr(contains("is checked out at"));
    }
    assert!(repo.has_branch("feature"));
}

#[test]
fn worktree_path_with_newline_is_shown_in_full() {
    let repo = Repo::new("main");
    repo.feature_branch("main", "feature");
    repo.git(&["merge", "--quiet", "--ff-only", "feature"]);
    let other = repo.work.with_file_name("other\nworktree");
    repo.git(&[
        "worktree",
        "add",
        "--quiet",
        other.to_str().unwrap(),
        "feature",
    ]);
    repo.bin()
        .args(["-n", "feature"])
        .assert()
        .failure()
        .stderr(contains(format!("is checked out at '{}'", other.display())));
    assert!(repo.has_branch("feature"));
}

#[test]
fn branch_identical_to_head_is_deleted() {
    assert_both(
        || {
            let repo = Repo::new("main");
            repo.git(&["branch", "same"]);
            repo
        },
        "same",
        true,
        "(merged into HEAD)",
    );
}

#[test]
fn merged_into_head_but_not_into_upstream_is_refused_like_git() {
    // `git branch -d` checks the upstream when one is set.
    assert_both(
        || {
            let repo = Repo::with_remote("main");
            repo.new_branch("feature");
            repo.git(&["push", "--quiet", "-u", "origin", "feature"]);
            repo.commit("feature.txt", "unpushed\n", "Unpushed");
            repo.checkout("main");
            repo.git(&["merge", "--quiet", "--ff-only", "feature"]);
            repo
        },
        "feature",
        false,
        "not into its upstream 'origin/feature'",
    );
}

#[test]
fn squash_merged_branch_with_upstream_is_deleted() {
    assert_both(
        || {
            let repo = Repo::with_remote("main");
            repo.feature_branch("main", "feature");
            repo.git(&["push", "--quiet", "-u", "origin", "feature"]);
            repo.squash_merge("feature");
            repo
        },
        "feature",
        true,
        "(squash-merged into HEAD)",
    );
}

#[test]
fn local_mode_compares_against_head_not_main() {
    // HEAD is a different branch, which has the squash.
    assert_both(
        || {
            let repo = Repo::new("main");
            repo.feature_branch("main", "feature");
            repo.new_branch("release");
            repo.squash_merge("feature");
            repo
        },
        "feature",
        true,
        "(squash-merged into HEAD)",
    );
}

#[test]
fn not_a_repository_is_an_error() {
    let tmp = tempfile::TempDir::new().unwrap();
    common::bin(tmp.path())
        .arg("feature")
        .assert()
        .failure()
        .stderr(contains("error:"));
}

#[test]
fn rebase_merged_branch_is_deleted() {
    assert_both(
        || {
            let repo = Repo::new("main");
            repo.feature_branch("main", "feature");
            repo.commit("other.txt", "other\n", "Unrelated");
            repo.rebase_merge("feature");
            repo
        },
        "feature",
        true,
        "(rebase-merged into HEAD)",
    );
}

#[test]
fn partly_rebase_merged_branch_is_refused() {
    assert_both(
        || {
            let repo = Repo::new("main");
            repo.feature_branch("main", "feature");
            repo.git(&["cherry-pick", "feature~1"]);
            repo
        },
        "feature",
        false,
        "no regular, squash or rebase merge found",
    );
}
