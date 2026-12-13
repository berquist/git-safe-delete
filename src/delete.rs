//! The local and remote deletion flows.

use anyhow::{Result, bail};

use crate::{
    cli::Cli,
    git::Git,
    merge_check::{self, MergeStatus},
};

/// The git config key with the default for `--into`.
pub const INTO_CONFIG_KEY: &str = "safe-delete.into";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Deleted(String),
    WouldDelete(String),
    Refused(String),
}

/// The branch that the check compares with.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Target {
    /// A full ref name, or `HEAD`.
    refname: String,
    /// The name to show, such as `upstream/devel`.
    display: String,
    /// The remote to fetch before the check, for a remote-tracking branch.
    remote: Option<String>,
}

impl Target {
    fn head() -> Self {
        Self {
            refname: "HEAD".to_owned(),
            display: "HEAD".to_owned(),
            remote: None,
        }
    }

    fn remote_branch(remote: &str, branch: &str) -> Self {
        Self {
            refname: format!("refs/remotes/{remote}/{branch}"),
            display: format!("{remote}/{branch}"),
            remote: Some(remote.to_owned()),
        }
    }

    fn is_head(&self) -> bool {
        self.refname == "HEAD"
    }
}

pub fn run(cli: &Cli) -> Result<Outcome> {
    let git = Git::new(&cli.dir).verbose(cli.verbose);
    let branch = cli.branch.as_str();
    if !git.is_valid_branch_name(branch)? {
        bail!("'{branch}' is not a valid branch name");
    }
    // An empty value in the config means "not set", so that a repository
    // can turn off a value from the global config.
    let into = match &cli.into {
        Some(spec) => Some(spec.clone()),
        None => git.config(INTO_CONFIG_KEY)?.filter(|spec| !spec.is_empty()),
    };
    // Run `git remote` only once, and only when --remote or --into needs it.
    let needs_remotes = cli.remote.is_some() || into.as_deref().is_some_and(|spec| spec != "HEAD");
    let remotes = if needs_remotes {
        git.remotes()?
    } else {
        Vec::new()
    };
    let into = into
        .map(|spec| resolve_into(&git, &remotes, &spec))
        .transpose()?;
    match &cli.remote {
        None => run_local(&git, branch, into, cli.dry_run),
        Some(remote) => run_remote(&git, &remotes, remote, branch, into, cli.dry_run),
    }
}

/// The target for an `--into` value: `<remote>/<branch>` when it starts
/// with the name of a remote, else a local branch, or HEAD.
fn resolve_into(git: &Git, remotes: &[String], spec: &str) -> Result<Target> {
    if spec == "HEAD" {
        return Ok(Target::head());
    }
    if let Some((remote, branch)) = split_remote_branch(remotes, spec) {
        return Ok(Target::remote_branch(remote, branch));
    }
    if git.is_valid_branch_name(spec)? {
        return Ok(Target {
            refname: format!("refs/heads/{spec}"),
            display: spec.to_owned(),
            remote: None,
        });
    }
    bail!("--into '{spec}' is not <remote>/<branch>, a local branch, or HEAD")
}

/// Split `<remote>/<branch>` for one of `remotes`.  A remote name can
/// contain a slash, so the longest remote name that matches wins.
fn split_remote_branch<'a>(remotes: &'a [String], spec: &'a str) -> Option<(&'a str, &'a str)> {
    remotes
        .iter()
        .filter_map(|remote| {
            let branch = spec.strip_prefix(remote.as_str())?.strip_prefix('/')?;
            (!branch.is_empty()).then_some((remote.as_str(), branch))
        })
        .max_by_key(|(remote, _)| remote.len())
}

fn describe(status: MergeStatus, target: &str) -> String {
    match status {
        MergeStatus::RegularMerged => format!("merged into {target}"),
        MergeStatus::SquashMerged => format!("squash-merged into {target}"),
        MergeStatus::RebaseMerged => format!("rebase-merged into {target}"),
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

/// Make sure that the target exists, after a fetch of its remote unless
/// `fetched` already is that remote.  Fetch also in a dry run: it changes
/// only remote-tracking refs, and without it the answer can be out of date.
fn prepare_target(git: &Git, target: &Target, fetched: Option<&str>) -> Result<()> {
    if let Some(remote) = &target.remote
        && fetched != Some(remote.as_str())
    {
        git.fetch_prune(remote)?;
    }
    if git.resolve_commit(&target.refname)?.is_none() {
        if target.is_head() {
            bail!("HEAD does not point to a commit");
        }
        bail!("'{}' not found", target.display);
    }
    Ok(())
}

fn run_local(git: &Git, branch: &str, into: Option<Target>, dry_run: bool) -> Result<Outcome> {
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
    let target = into.unwrap_or_else(Target::head);
    prepare_target(git, &target, None)?;
    if target.refname == refname {
        return Ok(Outcome::Refused(format!(
            "branch '{branch}' is the branch to check against"
        )));
    }

    let status = merge_check::check(git, &refname, &target.refname)?;
    let what = format!("branch '{branch}' ({})", describe(status, &target.display));
    match status {
        MergeStatus::NotMerged => Ok(Outcome::Refused(format!(
            "branch '{branch}' is not merged into {} (no regular, squash or rebase merge found)",
            target.display
        ))),
        MergeStatus::RegularMerged if target.is_head() => {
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
        // `git branch -d` does not know about squash and rebase merges, and
        // it checks HEAD or the upstream, not the --into target.  The check
        // above is the proof, so force it.
        MergeStatus::RegularMerged | MergeStatus::SquashMerged | MergeStatus::RebaseMerged => {
            act(dry_run, what, format!("git branch -D {branch}"), || {
                git.delete_local_branch(branch, true)
            })
        }
    }
}

fn run_remote(
    git: &Git,
    remotes: &[String],
    remote: &str,
    branch: &str,
    into: Option<Target>,
    dry_run: bool,
) -> Result<Outcome> {
    if !remotes.iter().any(|name| name == remote) {
        bail!("remote '{remote}' does not exist");
    }
    // Fetch also in a dry run: it changes only remote-tracking refs, and
    // without it the answer can be out of date.
    git.fetch_prune(remote)?;

    // Find the default branch also with --into: it must never be deleted.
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
    let target = into.unwrap_or_else(|| Target::remote_branch(remote, &default));
    prepare_target(git, &target, Some(remote))?;
    if target.refname == branch_ref {
        return Ok(Outcome::Refused(format!(
            "branch '{remote}/{branch}' is the branch to check against"
        )));
    }

    let status = merge_check::check(git, &branch_ref, &target.refname)?;
    match status {
        MergeStatus::NotMerged => Ok(Outcome::Refused(format!(
            "branch '{remote}/{branch}' is not merged into {} (no regular, squash or rebase merge found)",
            target.display
        ))),
        MergeStatus::RegularMerged | MergeStatus::SquashMerged | MergeStatus::RebaseMerged => act(
            dry_run,
            format!(
                "branch '{branch}' on remote '{remote}' ({})",
                describe(status, &target.display)
            ),
            format!("git push {remote} --delete refs/heads/{branch}"),
            || git.delete_remote_branch(remote, branch),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(remotes: &[&str]) -> Vec<String> {
        remotes.iter().map(|&name| name.to_owned()).collect()
    }

    #[test]
    fn split_remote_and_branch() {
        let remotes = names(&["origin", "upstream"]);
        assert_eq!(
            split_remote_branch(&remotes, "upstream/devel"),
            Some(("upstream", "devel"))
        );
        assert_eq!(
            split_remote_branch(&remotes, "origin/release/2.0"),
            Some(("origin", "release/2.0"))
        );
    }

    #[test]
    fn split_needs_a_known_remote_and_a_branch() {
        let remotes = names(&["origin"]);
        assert_eq!(split_remote_branch(&remotes, "devel"), None);
        assert_eq!(split_remote_branch(&remotes, "fork/devel"), None);
        assert_eq!(split_remote_branch(&remotes, "origin/"), None);
        assert_eq!(split_remote_branch(&remotes, "origin"), None);
        // "origin" is a prefix of "origin-fork", but not a path prefix.
        assert_eq!(split_remote_branch(&remotes, "origin-fork/devel"), None);
    }

    #[test]
    fn split_prefers_the_longest_remote() {
        let remotes = names(&["up", "up/stream"]);
        assert_eq!(
            split_remote_branch(&remotes, "up/stream/devel"),
            Some(("up/stream", "devel"))
        );
        assert_eq!(
            split_remote_branch(&remotes, "up/devel"),
            Some(("up", "devel"))
        );
    }
}
