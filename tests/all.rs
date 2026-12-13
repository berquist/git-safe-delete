//! `--all`: check every local branch, or every branch on a remote.

mod common;

use common::Repo;
use predicates::{prelude::PredicateBooleanExt, str::contains};

/// Make `branch` from the current branch with two commits to its own file,
/// then go back.  Each branch gets other commits than the others.
fn two_commits(repo: &Repo, base: &str, branch: &str) {
    let file = format!("{branch}.txt");
    repo.new_branch(branch);
    repo.commit(&file, "1\n", &format!("{branch} part 1"));
    repo.commit(&file, "1\n2\n", &format!("{branch} part 2"));
    repo.checkout(base);
}

/// On `main`: `merged` (fast-forward), `squashed`, `rebased` (two commits)
/// and `open` (not merged).
fn local_branches() -> Repo {
    let repo = Repo::new("main");
    two_commits(&repo, "main", "merged");
    repo.git(&["merge", "--quiet", "--ff-only", "merged"]);
    two_commits(&repo, "main", "squashed");
    repo.squash_merge("squashed");
    two_commits(&repo, "main", "rebased");
    // Without a new commit below them, the copies could get the same hashes.
    repo.commit("other.txt", "other\n", "Unrelated");
    repo.rebase_merge("rebased");
    repo.new_branch("open");
    repo.commit("open.txt", "open\n", "Not merged");
    repo.checkout("main");
    repo
}

#[test]
fn all_dry_run_lists_every_local_branch() {
    let repo = local_branches();
    repo.bin()
        .args(["--all", "-n"])
        .assert()
        .success()
        .stdout(contains(
            "would delete branch 'merged' (merged into HEAD): git branch -d merged",
        ))
        .stdout(contains(
            "would delete branch 'squashed' (squash-merged into HEAD)",
        ))
        .stdout(contains(
            "would delete branch 'rebased' (rebase-merged into HEAD)",
        ))
        .stdout(contains("keeping: branch 'open' is not merged into HEAD"))
        .stdout(contains("keeping: branch 'main' is checked out at"));
    for branch in ["main", "merged", "squashed", "rebased", "open"] {
        assert!(repo.has_branch(branch), "{branch}");
    }
}

#[test]
fn all_deletes_only_merged_local_branches() {
    let repo = local_branches();
    repo.bin()
        .arg("--all")
        .assert()
        .success()
        .stdout(contains("deleted branch 'merged'"))
        .stdout(contains("deleted branch 'squashed'"))
        .stdout(contains("deleted branch 'rebased'"))
        .stdout(contains("keeping: branch 'open'"));
    for branch in ["merged", "squashed", "rebased"] {
        assert!(!repo.has_branch(branch), "{branch}");
    }
    assert!(repo.has_branch("main"));
    assert!(repo.has_branch("open"));
}

#[test]
fn all_with_nothing_to_delete_succeeds() {
    let repo = Repo::new("main");
    repo.bin()
        .arg("--all")
        .assert()
        .success()
        .stdout(contains("keeping: branch 'main' is checked out at"));
}

/// `origin` has `main`, `squashed` (squash-merged into `main`), `merged`
/// (fast-forward) and `open` (not merged).
fn remote_branches() -> Repo {
    let repo = Repo::with_remote("main");
    two_commits(&repo, "main", "squashed");
    two_commits(&repo, "main", "merged");
    repo.new_branch("open");
    repo.commit("open.txt", "open\n", "Not merged");
    repo.checkout("main");
    repo.git(&["push", "--quiet", "origin", "squashed", "merged", "open"]);
    repo.squash_merge("squashed");
    repo.git(&["merge", "--quiet", "--no-edit", "merged"]);
    repo.git(&["push", "--quiet", "origin", "main"]);
    repo
}

#[test]
fn all_on_a_remote_dry_run() {
    let repo = remote_branches();
    repo.bin()
        .args(["--all", "-n", "--remote", "origin"])
        .assert()
        .success()
        .stdout(contains(
            "would delete branch 'squashed' on remote 'origin' (squash-merged into origin/main): git push origin --delete refs/heads/squashed",
        ))
        .stdout(contains(
            "would delete branch 'merged' on remote 'origin' (merged into origin/main)",
        ))
        .stdout(contains("keeping: branch 'origin/open' is not merged"))
        .stdout(contains("keeping: 'main' is the default branch of remote 'origin'"))
        // The symref refs/remotes/origin/HEAD is not a branch.
        .stdout(contains("'HEAD'").not());
    for branch in ["main", "squashed", "merged", "open"] {
        assert!(repo.remote_has_branch(branch), "{branch}");
    }
}

#[test]
fn all_on_a_remote_deletes_with_one_push() {
    let repo = remote_branches();
    let out = repo
        .bin()
        .args(["--all", "-v", "--remote", "origin"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let stderr = String::from_utf8(out.stderr).unwrap();
    let pushes: Vec<_> = stderr.lines().filter(|l| l.contains(" push ")).collect();
    assert_eq!(pushes.len(), 1, "{stderr}");
    assert!(
        pushes[0].ends_with(" push origin --delete refs/heads/merged refs/heads/squashed"),
        "{}",
        pushes[0]
    );
    let fetches = stderr.lines().filter(|l| l.contains(" fetch ")).count();
    assert_eq!(fetches, 1, "{stderr}");
    assert!(!repo.remote_has_branch("squashed"));
    assert!(!repo.remote_has_branch("merged"));
    assert!(repo.remote_has_branch("main"));
    assert!(repo.remote_has_branch("open"));
    // Remote mode does not touch the local branches.
    assert!(repo.has_branch("squashed"));
}

#[test]
fn all_on_a_remote_with_into() {
    let repo = remote_branches();
    repo.git(&["checkout", "--quiet", "-b", "devel", "origin/open"]);
    repo.git(&["push", "--quiet", "origin", "devel"]);
    repo.checkout("main");
    repo.bin()
        .args([
            "--all",
            "-n",
            "--remote",
            "origin",
            "--into",
            "origin/devel",
        ])
        .assert()
        .success()
        .stdout(contains(
            "keeping: branch 'origin/devel' is the branch to check against",
        ))
        .stdout(contains(
            "would delete branch 'open' on remote 'origin' (merged into origin/devel)",
        ))
        .stdout(contains(
            "keeping: branch 'origin/squashed' is not merged into origin/devel",
        ));
}

#[test]
fn all_and_a_branch_conflict() {
    let repo = Repo::new("main");
    repo.bin()
        .args(["--all", "main"])
        .assert()
        .failure()
        .stderr(contains("cannot be used with"));
}

#[test]
fn branch_or_all_is_required() {
    let repo = Repo::new("main");
    repo.bin()
        .arg("-n")
        .assert()
        .failure()
        .stderr(contains("<BRANCH|--all>"));
}
