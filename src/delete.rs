//! The local and remote deletion flows.

use anyhow::{Context, Result, anyhow, bail};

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

pub fn run(cli: &Cli) -> Result<Vec<Result<Outcome>>> {
    let git = Git::new(&cli.dir).verbose(cli.verbose);
    if let Some(branch) = &cli.branch
        && !git.is_valid_branch_name(branch)?
    {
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

    let plans: Vec<Result<Plan>>;
    let results = match &cli.remote {
        None => {
            let local = Local::new(&git, into)?;
            let branches = match &cli.branch {
                Some(branch) => vec![branch.clone()],
                None => local_branch_names(&git.refs_under("refs/heads/")?),
            };
            plans = plan_each(&branches, cli.all, |branch| local.plan(branch));
            local.execute(plans, cli.dry_run)
        }
        Some(remote) => {
            let ctx = Remote::new(&git, &remotes, remote, into)?;
            let branches = match &cli.branch {
                Some(branch) => vec![branch.clone()],
                None => remote_branch_names(
                    remote,
                    &remotes,
                    &git.refs_under(&format!("refs/remotes/{remote}/"))?,
                ),
            };
            plans = plan_each(&branches, cli.all, |branch| ctx.plan(branch));
            ctx.execute(plans, cli.dry_run)
        }
    };
    Ok(results)
}

/// What to do with one branch, after its checks.
#[derive(Debug)]
enum Plan {
    /// Delete the branch.  `what` names it and says how it is merged, and
    /// `force` says if a local branch needs `git branch -D`.
    Delete {
        branch: String,
        what: String,
        force: bool,
    },
    Refuse(String),
}

/// Make a plan for each branch.  With --all, an error names the branch,
/// because the message alone may not.
fn plan_each(
    branches: &[String],
    all: bool,
    plan: impl Fn(&str) -> Result<Plan>,
) -> Vec<Result<Plan>> {
    branches
        .iter()
        .map(|branch| {
            let result = plan(branch);
            if all {
                result.with_context(|| format!("branch '{branch}'"))
            } else {
                result
            }
        })
        .collect()
}

/// The names of the local branches, from the full ref names.
fn local_branch_names(refs: &[String]) -> Vec<String> {
    refs.iter()
        .filter_map(|refname| refname.strip_prefix("refs/heads/"))
        .map(str::to_owned)
        .collect()
}

/// The names of the branches of `remote`, from the full ref names under
/// `refs/remotes/<remote>/`.  Leave out the `HEAD` symref, and the refs of a
/// remote whose name starts with `<remote>/` (for `origin`, the refs of a
/// remote `origin/fork`).
fn remote_branch_names(remote: &str, remotes: &[String], refs: &[String]) -> Vec<String> {
    let prefix = format!("refs/remotes/{remote}/");
    refs.iter()
        .filter_map(|refname| refname.strip_prefix(&prefix))
        .filter(|&branch| {
            branch != "HEAD"
                && split_remote_branch(remotes, &format!("{remote}/{branch}"))
                    == Some((remote, branch))
        })
        .map(str::to_owned)
        .collect()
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

/// The dry-run message for a planned deletion.
fn would_delete(what: &str, command: &str) -> Outcome {
    Outcome::WouldDelete(format!("dry run: would delete {what}: {command}"))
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

/// The checks for local branches, against one target.
struct Local<'a> {
    git: &'a Git,
    target: Target,
}

impl<'a> Local<'a> {
    fn new(git: &'a Git, into: Option<Target>) -> Result<Self> {
        let target = into.unwrap_or_else(Target::head);
        prepare_target(git, &target, None)?;
        Ok(Self { git, target })
    }

    fn plan(&self, branch: &str) -> Result<Plan> {
        let git = self.git;
        let target = &self.target;
        let refname = format!("refs/heads/{branch}");
        if git.resolve_commit(&refname)?.is_none() {
            bail!("branch '{branch}' not found");
        }
        if let Some(path) = git.worktree_with_branch(&refname)? {
            return Ok(Plan::Refuse(format!(
                "branch '{branch}' is checked out at '{}'",
                path.display()
            )));
        }
        if target.refname == refname {
            return Ok(Plan::Refuse(format!(
                "branch '{branch}' is the branch to check against"
            )));
        }

        let status = merge_check::check(git, &refname, &target.refname)?;
        let what = format!("branch '{branch}' ({})", describe(status, &target.display));
        let force = match status {
            MergeStatus::NotMerged => {
                return Ok(Plan::Refuse(format!(
                    "branch '{branch}' is not merged into {} (no regular, squash or rebase merge found)",
                    target.display
                )));
            }
            MergeStatus::RegularMerged if target.is_head() => {
                // `git branch -d` checks the upstream, not HEAD, when the
                // branch has one.  Make the same check here, so a dry run
                // gives the same answer as a real run.
                if let Some((upstream, short)) = git.upstream_of(&refname)?
                    && git.resolve_commit(&upstream)?.is_some()
                    && !git.is_ancestor(&refname, &upstream)?
                {
                    return Ok(Plan::Refuse(format!(
                        "branch '{branch}' is merged into HEAD but not into its upstream '{short}', so `git branch -d` would refuse it"
                    )));
                }
                false
            }
            // `git branch -d` does not know about squash and rebase merges,
            // and it checks HEAD or the upstream, not the --into target.
            // The check above is the proof, so force it.
            MergeStatus::RegularMerged | MergeStatus::SquashMerged | MergeStatus::RebaseMerged => {
                true
            }
        };
        Ok(Plan::Delete {
            branch: branch.to_owned(),
            what,
            force,
        })
    }

    fn execute(&self, plans: Vec<Result<Plan>>, dry_run: bool) -> Vec<Result<Outcome>> {
        plans
            .into_iter()
            .map(|plan| match plan? {
                Plan::Refuse(msg) => Ok(Outcome::Refused(msg)),
                Plan::Delete {
                    branch,
                    what,
                    force,
                } => {
                    if dry_run {
                        let flag = if force { "-D" } else { "-d" };
                        Ok(would_delete(&what, &format!("git branch {flag} {branch}")))
                    } else {
                        self.git.delete_local_branch(&branch, force)?;
                        Ok(Outcome::Deleted(format!("deleted {what}")))
                    }
                }
            })
            .collect()
    }
}

/// The checks for the branches of one remote, against one target.
struct Remote<'a> {
    git: &'a Git,
    remote: &'a str,
    default: String,
    target: Target,
}

impl<'a> Remote<'a> {
    fn new(
        git: &'a Git,
        remotes: &[String],
        remote: &'a str,
        into: Option<Target>,
    ) -> Result<Self> {
        if !remotes.iter().any(|name| name == remote) {
            bail!("remote '{remote}' does not exist");
        }
        // Fetch also in a dry run: it changes only remote-tracking refs, and
        // without it the answer can be out of date.
        git.fetch_prune(remote)?;
        // Find the default branch also with --into: it must never be
        // deleted.
        let default = git.default_branch(remote)?;
        let target = into.unwrap_or_else(|| Target::remote_branch(remote, &default));
        prepare_target(git, &target, Some(remote))?;
        Ok(Self {
            git,
            remote,
            default,
            target,
        })
    }

    fn plan(&self, branch: &str) -> Result<Plan> {
        let remote = self.remote;
        let target = &self.target;
        let branch_ref = format!("refs/remotes/{remote}/{branch}");
        if self.git.resolve_commit(&branch_ref)?.is_none() {
            bail!("branch '{branch}' not found on remote '{remote}'");
        }
        if branch == self.default {
            return Ok(Plan::Refuse(format!(
                "'{branch}' is the default branch of remote '{remote}'"
            )));
        }
        if target.refname == branch_ref {
            return Ok(Plan::Refuse(format!(
                "branch '{remote}/{branch}' is the branch to check against"
            )));
        }

        let status = merge_check::check(self.git, &branch_ref, &target.refname)?;
        Ok(match status {
            MergeStatus::NotMerged => Plan::Refuse(format!(
                "branch '{remote}/{branch}' is not merged into {} (no regular, squash or rebase merge found)",
                target.display
            )),
            MergeStatus::RegularMerged | MergeStatus::SquashMerged | MergeStatus::RebaseMerged => {
                Plan::Delete {
                    branch: branch.to_owned(),
                    what: format!(
                        "branch '{branch}' on remote '{remote}' ({})",
                        describe(status, &target.display)
                    ),
                    force: false,
                }
            }
        })
    }

    /// Delete all planned branches with one `git push`.
    fn execute(&self, plans: Vec<Result<Plan>>, dry_run: bool) -> Vec<Result<Outcome>> {
        let remote = self.remote;
        let branches: Vec<&str> = plans
            .iter()
            .filter_map(|plan| match plan {
                Ok(Plan::Delete { branch, .. }) => Some(branch.as_str()),
                _ => None,
            })
            .collect();
        // git push prints which refs it deleted, so after a failure the
        // user can see which deletions went through.
        let pushed = if dry_run || branches.is_empty() {
            Ok(())
        } else {
            self.git
                .delete_remote_branches(remote, &branches)
                .map_err(|err| {
                    format!(
                        "{err:#} (the output of `git push` above shows which branches it deleted)"
                    )
                })
        };
        plans
            .into_iter()
            .map(|plan| match plan? {
                Plan::Refuse(msg) => Ok(Outcome::Refused(msg)),
                Plan::Delete { branch, what, .. } => {
                    if dry_run {
                        Ok(would_delete(
                            &what,
                            &format!("git push {remote} --delete refs/heads/{branch}"),
                        ))
                    } else {
                        match &pushed {
                            Ok(()) => Ok(Outcome::Deleted(format!("deleted {what}"))),
                            Err(err) => Err(anyhow!("cannot delete {what}: {err}")),
                        }
                    }
                }
            })
            .collect()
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

    fn refs(names: &[&str]) -> Vec<String> {
        names.iter().map(|&name| name.to_owned()).collect()
    }

    #[test]
    fn local_branch_names_drop_the_prefix() {
        assert_eq!(
            local_branch_names(&refs(&["refs/heads/main", "refs/heads/feature/x"])),
            ["main", "feature/x"]
        );
        assert!(local_branch_names(&[]).is_empty());
    }

    #[test]
    fn remote_branch_names_leave_out_head() {
        let remotes = names(&["origin"]);
        let all = refs(&[
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
            "refs/remotes/origin/feature/x",
        ]);
        assert_eq!(
            remote_branch_names("origin", &remotes, &all),
            ["main", "feature/x"]
        );
    }

    #[test]
    fn remote_branch_names_leave_out_a_longer_remote() {
        let remotes = names(&["up", "up/stream"]);
        let all = refs(&["refs/remotes/up/devel", "refs/remotes/up/stream/main"]);
        assert_eq!(remote_branch_names("up", &remotes, &all), ["devel"]);
        assert_eq!(remote_branch_names("up/stream", &remotes, &all), ["main"]);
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
