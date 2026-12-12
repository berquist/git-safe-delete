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
    Ok(if cherry.lines().any(|line| line.starts_with('-')) {
        MergeStatus::SquashMerged
    } else {
        MergeStatus::NotMerged
    })
}
