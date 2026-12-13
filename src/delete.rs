//! The local and remote deletion flows.

use anyhow::{Result, anyhow, bail};

use crate::{
    cli::Cli,
    git::Git,
    merge_check::{self, MergeStatus},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Deleted(String),
    WouldDelete(String),
    Refused(String),
}

pub fn run(cli: &Cli) -> Result<Outcome> {
    let git = Git::new(&cli.dir).verbose(cli.verbose);
    let branch = cli.branch.as_str();
    if !git.is_valid_branch_name(branch)? {
        bail!("'{branch}' is not a valid branch name");
    }
    match &cli.remote {
        None => run_local(&git, branch, cli.dry_run),
        Some(remote) => run_remote(&git, remote, branch, cli.dry_run),
    }
}

fn describe(status: MergeStatus, target: &str) -> String {
    match status {
        MergeStatus::RegularMerged => format!("merged into {target}"),
        MergeStatus::SquashMerged => format!("squash-merged into {target}"),
        MergeStatus::NotMerged => format!("not merged into {target}"),
    }
}

/// Print-or-do for the final, destructive step.
fn act(
    dry_run: bool,
    what: String,
    command: String,
    delete: impl FnOnce() -> Result<()>,
) -> Result<Outcome> {
    if dry_run {
        Ok(Outcome::WouldDelete(format!(
            "dry run: would delete {what}: {command}"
        )))
    } else {
        delete()?;
        Ok(Outcome::Deleted(format!("deleted {what}")))
    }
}

fn run_local(git: &Git, branch: &str, dry_run: bool) -> Result<Outcome> {
    let refname = format!("refs/heads/{branch}");
    if git.resolve_commit(&refname)?.is_none() {
        bail!("branch '{branch}' not found");
    }
    if let Some(path) = git.worktree_with_branch(&refname)? {
        return Ok(Outcome::Refused(format!(
            "branch '{branch}' is checked out at '{}'",
            path.display()
        )));
    }
    if git.resolve_commit("HEAD")?.is_none() {
        bail!("HEAD does not point to a commit");
    }

    let status = merge_check::check(git, &refname, "HEAD")?;
    let what = format!("branch '{branch}' ({})", describe(status, "HEAD"));
    match status {
        MergeStatus::NotMerged => Ok(Outcome::Refused(format!(
            "branch '{branch}' is not merged into HEAD (no regular merge and no squash merge found)"
        ))),
        MergeStatus::RegularMerged => {
            // `git branch -d` checks the upstream, not HEAD, when the branch
            // has one.  Make the same check here, so a dry run gives the
            // same answer as a real run.
            if let Some((upstream, short)) = git.upstream_of(&refname)?
                && git.resolve_commit(&upstream)?.is_some()
                && !git.is_ancestor(&refname, &upstream)?
            {
                return Ok(Outcome::Refused(format!(
                    "branch '{branch}' is merged into HEAD but not into its upstream '{short}', so `git branch -d` would refuse it"
                )));
            }
            act(dry_run, what, format!("git branch -d {branch}"), || {
                git.delete_local_branch(branch, false)
            })
        }
        // `git branch -d` does not know about squash merges, so force it.
        MergeStatus::SquashMerged => act(dry_run, what, format!("git branch -D {branch}"), || {
            git.delete_local_branch(branch, true)
        }),
    }
}

fn run_remote(git: &Git, remote: &str, branch: &str, dry_run: bool) -> Result<Outcome> {
    if !git.remote_exists(remote)? {
        bail!("remote '{remote}' does not exist");
    }
    // Fetch also in a dry run: it changes only remote-tracking refs, and
    // without it the answer can be out of date.
    git.fetch_prune(remote)?;

    let default = git.default_branch(remote)?;
    let branch_ref = format!("refs/remotes/{remote}/{branch}");
    if git.resolve_commit(&branch_ref)?.is_none() {
        bail!("branch '{branch}' not found on remote '{remote}'");
    }
    if branch == default {
        return Ok(Outcome::Refused(format!(
            "'{branch}' is the default branch of remote '{remote}'"
        )));
    }
    let target_ref = format!("refs/remotes/{remote}/{default}");
    git.resolve_commit(&target_ref)?
        .ok_or_else(|| anyhow!("default branch '{remote}/{default}' not found"))?;

    let target = format!("{remote}/{default}");
    let status = merge_check::check(git, &branch_ref, &target_ref)?;
    match status {
        MergeStatus::NotMerged => Ok(Outcome::Refused(format!(
            "branch '{remote}/{branch}' is not merged into {target} (no regular merge and no squash merge found)"
        ))),
        MergeStatus::RegularMerged | MergeStatus::SquashMerged => act(
            dry_run,
            format!(
                "branch '{branch}' on remote '{remote}' ({})",
                describe(status, &target)
            ),
            format!("git push {remote} --delete refs/heads/{branch}"),
            || git.delete_remote_branch(remote, branch),
        ),
    }
}
