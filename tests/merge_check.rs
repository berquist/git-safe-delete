//! Direct tests of the library, without the CLI.

mod common;

use common::Repo;
use git_safe_delete::{
    git::Git,
    merge_check::{MergeStatus, check},
};

fn status(repo: &Repo, branch: &str, target: &str) -> MergeStatus {
    check(&Git::new(&repo.work), branch, target).unwrap()
}

#[test]
fn regular_merge() {
    let repo = Repo::new("main");
    repo.feature_branch("main", "feature");
    repo.git(&["merge", "--quiet", "--ff-only", "feature"]);
    assert_eq!(status(&repo, "feature", "main"), MergeStatus::RegularMerged);
}

#[test]
fn squash_merge_is_found_through_unrelated_commits() {
    let repo = Repo::new("main");
    repo.feature_branch("main", "feature");
    repo.commit("a.txt", "a\n", "Before");
    repo.squash_merge("feature");
    for i in 0..5 {
        repo.commit("b.txt", &format!("{i}\n"), "After");
    }
    assert_eq!(status(&repo, "feature", "main"), MergeStatus::SquashMerged);
    // The other direction is not a merge.
    assert_eq!(status(&repo, "main", "feature"), MergeStatus::NotMerged);
}

#[test]
fn unrelated_histories_are_not_merged() {
    let repo = Repo::new("main");
    repo.git(&["checkout", "--quiet", "--orphan", "orphan"]);
    repo.commit("orphan.txt", "o\n", "Orphan root");
    assert_eq!(status(&repo, "orphan", "main"), MergeStatus::NotMerged);
}

#[test]
fn synthetic_commit_leaves_no_ref() {
    let repo = Repo::new("main");
    repo.feature_branch("main", "feature");
    repo.squash_merge("feature");
    let before = repo.git(&["for-each-ref"]);
    assert_eq!(status(&repo, "feature", "main"), MergeStatus::SquashMerged);
    assert_eq!(repo.git(&["for-each-ref"]), before);
}

#[test]
fn default_branch_falls_back_to_set_head() {
    let repo = Repo::with_remote("trunk");
    let git = Git::new(&repo.work);
    // Make sure the symref is not set, whatever this git version does.
    if common::has_ref(&repo.work, "refs/remotes/origin/HEAD") {
        repo.git(&["remote", "set-head", "origin", "--delete"]);
    }
    assert!(!common::has_ref(&repo.work, "refs/remotes/origin/HEAD"));
    assert_eq!(git.default_branch("origin").unwrap(), "trunk");
    assert!(common::has_ref(&repo.work, "refs/remotes/origin/HEAD"));
}

#[test]
fn rebase_merge_of_several_commits() {
    let repo = Repo::new("main");
    repo.feature_branch("main", "feature");
    repo.commit("a.txt", "a\n", "Before");
    repo.rebase_merge("feature");
    repo.commit("b.txt", "b\n", "After");
    assert_eq!(status(&repo, "feature", "main"), MergeStatus::RebaseMerged);
}

#[test]
fn one_commit_rebase_merge_is_found_by_the_squash_check() {
    let repo = Repo::new("main");
    repo.new_branch("feature");
    repo.commit("feature.txt", "one\n", "Only commit");
    repo.checkout("main");
    repo.commit("a.txt", "a\n", "Before");
    repo.rebase_merge("feature");
    assert_eq!(status(&repo, "feature", "main"), MergeStatus::SquashMerged);
}
