//! Is a branch already merged into a target, by a regular merge or by a
//! squash merge?

use anyhow::Result;

use crate::git::Git;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeStatus {
    NotMerged,
    /// The branch tip is an ancestor of the target (what `git branch -d`
    /// checks).
    RegularMerged,
    /// A commit on the target has the same patch as all of the branch's
    /// changes together.
    SquashMerged,
}

/// Check if `branch` is merged into `target`.  Both are any revisions that
/// git can resolve, such as `refs/heads/foo` or `HEAD`.
///
/// For the squash check, make a commit with the branch's tree whose parent
/// is the merge base.  Its diff is exactly the changes of the branch.
/// `git cherry` then compares its patch id with every commit on the target
/// since the merge base.  Unrelated commits on the target, before or after
/// the squash, do not change the result.
///
/// In the diagrams, `M` is the merge base of `branch` and `target`, and time
/// goes from left to right.
///
/// ```text
/// 1. Regular merge: the branch tip b2 is an ancestor of the target.
///    `git merge-base --is-ancestor b2 target` succeeds.
///
///          b1---b2                  branch
///         /       \
///    ----M---t1----X---t2           target
///
/// 2. Squash merge: the target has one commit Q with all of b1 + b2, and
///    b2 is not an ancestor of the target.
///
///          b1---b2                  branch
///         /
///    ----M---t1---Q---t2            target
///         \
///          S                        synthetic: tree of b2, parent M
///
///    diff(M, S) is b1 + b2 together, which is what a squash makes.
///    `git cherry target S` computes the patch id of S and of each of
///    t1, Q and t2:
///
///      patch-id(S) == patch-id(Q)  ->  "- S"  ->  SquashMerged
///      no commit matches           ->  "+ S"  ->  NotMerged
///
///    S has no ref, so it stays a loose object until `git gc`.
/// ```
pub fn check(git: &Git, branch: &str, target: &str) -> Result<MergeStatus> {
    if git.is_ancestor(branch, target)? {
        return Ok(MergeStatus::RegularMerged);
    }
    let Some(base) = git.merge_base(branch, target)? else {
        return Ok(MergeStatus::NotMerged);
    };
    let tree = git.tree_of(branch)?;
    if tree == git.tree_of(&base)? {
        // The branch has commits, but together they change nothing.  No
        // commit on the target can show that they were merged.
        return Ok(MergeStatus::NotMerged);
    }
    let synthetic = git.commit_tree(&tree, &base)?;
    let cherry = git.cherry(target, &synthetic)?;
    Ok(if cherry_has_equivalent(&cherry) {
        MergeStatus::SquashMerged
    } else {
        MergeStatus::NotMerged
    })
}

/// True when `git cherry` found a commit on the upstream with the same
/// patch: such a commit gets a `-` line, a commit with no match a `+` line.
fn cherry_has_equivalent(cherry: &str) -> bool {
    cherry.lines().any(|line| line.starts_with('-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    const OID: &str = "5a0c310283ba78c501ec00cb6ac0695920d9b22e";

    #[test]
    fn minus_line_is_an_equivalent_commit() {
        assert!(cherry_has_equivalent(&format!("- {OID}")));
    }

    #[test]
    fn plus_line_is_not() {
        assert!(!cherry_has_equivalent(&format!("+ {OID}")));
    }

    #[test]
    fn no_output_is_not() {
        // The synthetic commit is already in the upstream.  check() returns
        // RegularMerged before it gets here, but this must still be false.
        assert!(!cherry_has_equivalent(""));
    }

    #[test]
    fn any_minus_line_counts() {
        assert!(cherry_has_equivalent(&format!("+ {OID}\n- {OID}")));
    }
}
