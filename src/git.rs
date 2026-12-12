//! Thin wrapper around the `git` binary.  Every call passes an argv array,
//! never a shell string.

use std::{
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use anyhow::{Context, Result, anyhow, bail};

/// Identity for the synthetic commit that the squash check makes.  The
/// commit is never referenced, so the values do not matter, but
/// `git commit-tree` fails when no identity is configured.
const SYNTHETIC_IDENTITY: [(&str, &str); 4] = [
    ("GIT_AUTHOR_NAME", "git-safe-delete"),
    ("GIT_AUTHOR_EMAIL", "git-safe-delete@localhost"),
    ("GIT_COMMITTER_NAME", "git-safe-delete"),
    ("GIT_COMMITTER_EMAIL", "git-safe-delete@localhost"),
];

#[derive(Debug, Clone)]
pub struct Git {
    dir: PathBuf,
}

impl Git {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new("git");
        cmd.arg("-C").arg(&self.dir).args(args);
        cmd
    }

    fn describe(args: &[&str]) -> String {
        format!("git {}", args.join(" "))
    }

    /// Run git and capture its output, whatever the exit code.
    fn exec(&self, args: &[&str], env: &[(&str, &str)]) -> Result<Output> {
        let mut cmd = self.command(args);
        cmd.envs(env.iter().copied()).stdin(Stdio::null());
        cmd.output()
            .with_context(|| format!("cannot run `{}`", Self::describe(args)))
    }

    fn failure(args: &[&str], out: &Output) -> anyhow::Error {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let code = out
            .status
            .code()
            .map_or_else(|| "a signal".to_owned(), |c| format!("exit code {c}"));
        anyhow!(
            "`{}` failed with {code}: {}",
            Self::describe(args),
            stderr.trim()
        )
    }

    fn stdout(out: &Output) -> String {
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    /// Run git, require success, and return the trimmed stdout.
    fn run_env(&self, args: &[&str], env: &[(&str, &str)]) -> Result<String> {
        let out = self.exec(args, env)?;
        if out.status.success() {
            Ok(Self::stdout(&out))
        } else {
            Err(Self::failure(args, &out))
        }
    }

    pub fn run(&self, args: &[&str]) -> Result<String> {
        self.run_env(args, &[])
    }

    /// Run git for a yes/no question: exit 0 is `Some(stdout)`, exit 1 is
    /// `None`, anything else is an error.
    fn probe(&self, args: &[&str]) -> Result<Option<String>> {
        let out = self.exec(args, &[])?;
        match out.status.code() {
            Some(0) => Ok(Some(Self::stdout(&out))),
            Some(1) => Ok(None),
            _ => Err(Self::failure(args, &out)),
        }
    }

    /// Run git with the terminal attached, so the user sees progress and
    /// can answer credential prompts (fetch, push).
    fn run_attached(&self, args: &[&str]) -> Result<()> {
        let status = self
            .command(args)
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .status()
            .with_context(|| format!("cannot run `{}`", Self::describe(args)))?;
        if status.success() {
            Ok(())
        } else {
            bail!("`{}` failed with {status}", Self::describe(args))
        }
    }

    /// Is `refs/heads/<name>` a valid branch ref name?
    pub fn is_valid_branch_name(&self, name: &str) -> Result<bool> {
        let refname = format!("refs/heads/{name}");
        Ok(self
            .exec(&["check-ref-format", &refname], &[])?
            .status
            .success())
    }

    /// The commit that `rev` names, or `None` if it names nothing.
    pub fn resolve_commit(&self, rev: &str) -> Result<Option<String>> {
        let spec = format!("{rev}^{{commit}}");
        self.probe(&["rev-parse", "--verify", "--quiet", &spec])
    }

    pub fn tree_of(&self, rev: &str) -> Result<String> {
        let spec = format!("{rev}^{{tree}}");
        self.run(&["rev-parse", "--verify", &spec])
    }

    pub fn is_ancestor(&self, ancestor: &str, descendant: &str) -> Result<bool> {
        Ok(self
            .probe(&["merge-base", "--is-ancestor", ancestor, descendant])?
            .is_some())
    }

    /// The best common ancestor, or `None` if the histories are unrelated.
    pub fn merge_base(&self, a: &str, b: &str) -> Result<Option<String>> {
        self.probe(&["merge-base", a, b])
    }

    /// Make an unreferenced commit with `tree` and the single parent
    /// `parent`, and return its id.
    pub fn commit_tree(&self, tree: &str, parent: &str) -> Result<String> {
        self.run_env(
            &[
                "commit-tree",
                tree,
                "-p",
                parent,
                "-m",
                "git-safe-delete: synthetic squash of branch",
            ],
            &SYNTHETIC_IDENTITY,
        )
    }

    /// `git cherry <upstream> <head>`.
    pub fn cherry(&self, upstream: &str, head: &str) -> Result<String> {
        self.run(&["cherry", upstream, head])
    }

    /// The path of a worktree that has `refname` checked out, if any.
    pub fn worktree_with_branch(&self, refname: &str) -> Result<Option<PathBuf>> {
        let out = self.run(&["worktree", "list", "--porcelain"])?;
        let mut current: Option<&str> = None;
        for line in out.lines() {
            if let Some(path) = line.strip_prefix("worktree ") {
                current = Some(path);
            } else if line.strip_prefix("branch ") == Some(refname) {
                return Ok(current.map(PathBuf::from));
            }
        }
        Ok(None)
    }

    /// The configured upstream of a local branch as (full ref, short name).
    /// The upstream ref itself may no longer exist.
    pub fn upstream_of(&self, refname: &str) -> Result<Option<(String, String)>> {
        let out = self.run(&[
            "for-each-ref",
            "--format=%(upstream) %(upstream:short)",
            refname,
        ])?;
        Ok(out
            .split_once(' ')
            .filter(|(full, _)| !full.is_empty())
            .map(|(full, short)| (full.to_owned(), short.to_owned())))
    }

    pub fn remote_exists(&self, remote: &str) -> Result<bool> {
        Ok(self.run(&["remote"])?.lines().any(|line| line == remote))
    }

    pub fn fetch_prune(&self, remote: &str) -> Result<()> {
        self.run_attached(&["fetch", "--prune", remote])
    }

    fn remote_head(&self, remote: &str) -> Result<Option<String>> {
        let symref = format!("refs/remotes/{remote}/HEAD");
        let prefix = format!("refs/remotes/{remote}/");
        let Some(target) = self.probe(&["symbolic-ref", "--quiet", &symref])? else {
            return Ok(None);
        };
        target
            .strip_prefix(&prefix)
            .map(|branch| Some(branch.to_owned()))
            .ok_or_else(|| anyhow!("`{symref}` points outside `{prefix}`: {target}"))
    }

    /// The default branch of `remote`, from `refs/remotes/<remote>/HEAD`.
    /// When that symref is not set (usual after `git remote add`), ask the
    /// remote with `git remote set-head --auto` and read it again.
    pub fn default_branch(&self, remote: &str) -> Result<String> {
        if let Some(branch) = self.remote_head(remote)? {
            return Ok(branch);
        }
        self.run(&["remote", "set-head", remote, "--auto"])
            .with_context(|| format!("cannot find the default branch of remote '{remote}'"))?;
        self.remote_head(remote)?.ok_or_else(|| {
            anyhow!("cannot find the default branch of remote '{remote}': `refs/remotes/{remote}/HEAD` is still not set")
        })
    }

    pub fn delete_local_branch(&self, branch: &str, force: bool) -> Result<()> {
        let flag = if force { "-D" } else { "-d" };
        self.run(&["branch", flag, branch]).map(drop)
    }

    pub fn delete_remote_branch(&self, remote: &str, branch: &str) -> Result<()> {
        let refname = format!("refs/heads/{branch}");
        self.run_attached(&["push", remote, "--delete", &refname])
    }
}
