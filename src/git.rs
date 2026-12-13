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
    verbose: bool,
}

impl Git {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            verbose: false,
        }
    }

    /// Print each git command to stderr before it runs, as `set -x` does.
    pub fn verbose(mut self, verbose: bool) -> Self {
        self.verbose = verbose;
        self
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn command(&self, args: &[&str], env: &[(&str, &str)]) -> Command {
        if self.verbose {
            eprintln!("+ {}", self.trace(args, env));
        }
        let mut cmd = Command::new("git");
        cmd.arg("-C").arg(&self.dir).args(args);
        cmd.envs(env.iter().copied());
        cmd
    }

    /// The command line as a shell would take it, for `--verbose`.
    fn trace(&self, args: &[&str], env: &[(&str, &str)]) -> String {
        let dir = self.dir.to_string_lossy();
        env.iter()
            .map(|(name, value)| format!("{name}={}", shell_quote(value)))
            .chain(["git", "-C"].map(str::to_owned))
            .chain(
                std::iter::once(dir.as_ref())
                    .chain(args.iter().copied())
                    .map(shell_quote),
            )
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn describe(args: &[&str]) -> String {
        format!("git {}", args.join(" "))
    }

    /// Run git and capture its output, whatever the exit code.
    fn exec(&self, args: &[&str], env: &[(&str, &str)]) -> Result<Output> {
        let mut cmd = self.command(args, env);
        cmd.stdin(Stdio::null());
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
            .command(args, &[])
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
        let out = self.run(&["worktree", "list", "--porcelain", "-z"])?;
        Ok(parse_worktree_with_branch(&out, refname))
    }

    /// The configured upstream of a local branch as (full ref, short name).
    /// The upstream ref itself may no longer exist.
    pub fn upstream_of(&self, refname: &str) -> Result<Option<(String, String)>> {
        let out = self.run(&[
            "for-each-ref",
            "--format=%(upstream) %(upstream:short)",
            refname,
        ])?;
        Ok(parse_upstream(&out))
    }

    /// The names of all remotes.
    pub fn remotes(&self) -> Result<Vec<String>> {
        Ok(self.run(&["remote"])?.lines().map(str::to_owned).collect())
    }

    /// The value of a config key, or `None` when it is not set.
    pub fn config(&self, key: &str) -> Result<Option<String>> {
        self.probe(&["config", "--get", key])
    }

    pub fn fetch_prune(&self, remote: &str) -> Result<()> {
        self.run_attached(&["fetch", "--prune", remote])
    }

    fn remote_head(&self, remote: &str) -> Result<Option<String>> {
        let symref = format!("refs/remotes/{remote}/HEAD");
        let Some(target) = self.probe(&["symbolic-ref", "--quiet", &symref])? else {
            return Ok(None);
        };
        parse_remote_head(remote, &target).map(Some)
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

    /// Delete branches on `remote` with one `git push`, so that the user
    /// gives credentials only once.
    pub fn delete_remote_branches(&self, remote: &str, branches: &[&str]) -> Result<()> {
        let refnames: Vec<String> = branches.iter().map(|b| format!("refs/heads/{b}")).collect();
        let mut args = vec!["push", remote, "--delete"];
        args.extend(refnames.iter().map(String::as_str));
        self.run_attached(&args)
    }

    /// The full names of all refs under `prefix`, such as `refs/heads/`.
    pub fn refs_under(&self, prefix: &str) -> Result<Vec<String>> {
        Ok(self
            .run(&["for-each-ref", "--format=%(refname)", prefix])?
            .lines()
            .map(str::to_owned)
            .collect())
    }
}

/// `word` quoted for a POSIX shell, when it needs quotes.
fn shell_quote(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "%+,-./:=@^_".contains(c));
    if plain {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

/// The path of the worktree that has `refname` checked out, from the output
/// of `git worktree list --porcelain -z`.  Each field ends with a NUL and
/// each record ends with an empty field.  With `-z`, git does not quote the
/// paths, and a path can contain a newline.
fn parse_worktree_with_branch(porcelain: &str, refname: &str) -> Option<PathBuf> {
    let mut current: Option<&str> = None;
    for field in porcelain.split('\0') {
        if let Some(path) = field.strip_prefix("worktree ") {
            current = Some(path);
        } else if field.is_empty() {
            current = None;
        } else if field.strip_prefix("branch ") == Some(refname) {
            return current.map(PathBuf::from);
        }
    }
    None
}

/// The upstream as (full ref, short name), from the trimmed output of
/// `git for-each-ref --format='%(upstream) %(upstream:short)'`.  Without an
/// upstream, git prints only the space, which the trim removes.
fn parse_upstream(out: &str) -> Option<(String, String)> {
    out.split_once(' ')
        .filter(|(full, _)| !full.is_empty())
        .map(|(full, short)| (full.to_owned(), short.to_owned()))
}

/// The branch name from the target of `refs/remotes/<remote>/HEAD`.
fn parse_remote_head(remote: &str, target: &str) -> Result<String> {
    let prefix = format!("refs/remotes/{remote}/");
    target
        .strip_prefix(&prefix)
        .filter(|branch| !branch.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| anyhow!("`refs/remotes/{remote}/HEAD` points outside `{prefix}`: {target}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Output of `git worktree list --porcelain -z`, made from one record per
    /// slice of fields.
    fn porcelain(records: &[&[&str]]) -> String {
        records
            .iter()
            .map(|fields| {
                fields
                    .iter()
                    .map(|field| format!("{field}\0"))
                    .collect::<String>()
                    + "\0"
            })
            .collect()
    }

    const OID: &str = "HEAD 5a0c310283ba78c501ec00cb6ac0695920d9b22e";

    #[test]
    fn worktree_is_found_by_branch() {
        let out = porcelain(&[
            &["worktree /repo", OID, "branch refs/heads/main"],
            &["worktree /wt/feature", OID, "branch refs/heads/feature"],
        ]);
        assert_eq!(
            parse_worktree_with_branch(&out, "refs/heads/feature"),
            Some(PathBuf::from("/wt/feature"))
        );
        assert_eq!(
            parse_worktree_with_branch(&out, "refs/heads/main"),
            Some(PathBuf::from("/repo"))
        );
    }

    #[test]
    fn worktree_is_not_found_for_other_branch() {
        let out = porcelain(&[&["worktree /repo", OID, "branch refs/heads/main"]]);
        assert_eq!(parse_worktree_with_branch(&out, "refs/heads/feature"), None);
        assert_eq!(parse_worktree_with_branch("", "refs/heads/main"), None);
    }

    #[test]
    fn worktree_branch_must_match_the_full_ref() {
        let out = porcelain(&[&["worktree /repo", OID, "branch refs/heads/feature/x"]]);
        assert_eq!(parse_worktree_with_branch(&out, "refs/heads/feature"), None);
    }

    #[test]
    fn worktree_path_with_newline_and_spaces() {
        let out = porcelain(&[
            &["worktree /repo", OID, "branch refs/heads/main"],
            &["worktree /wt/a\nb c ", OID, "branch refs/heads/feature"],
        ]);
        assert_eq!(
            parse_worktree_with_branch(&out, "refs/heads/feature"),
            Some(PathBuf::from("/wt/a\nb c "))
        );
    }

    #[test]
    fn worktree_path_with_non_ascii_is_not_quoted() {
        let out = porcelain(&[&["worktree /wt/é dir", OID, "branch refs/heads/feature"]]);
        assert_eq!(
            parse_worktree_with_branch(&out, "refs/heads/feature"),
            Some(PathBuf::from("/wt/é dir"))
        );
    }

    #[test]
    fn worktree_detached_bare_and_locked_records_are_skipped() {
        let out = porcelain(&[
            &["worktree /bare", "bare"],
            &["worktree /wt/det", OID, "detached", "locked reason"],
            &[
                "worktree /wt/feature",
                OID,
                "branch refs/heads/feature",
                "prunable gitdir file points to non-existent location",
            ],
        ]);
        assert_eq!(
            parse_worktree_with_branch(&out, "refs/heads/feature"),
            Some(PathBuf::from("/wt/feature"))
        );
    }

    #[test]
    fn worktree_lock_reason_cannot_fake_a_branch() {
        // With -z, a lock reason with a newline stays in one field.
        let out = porcelain(&[&[
            "worktree /wt/det",
            OID,
            "detached",
            "locked x\nbranch refs/heads/feature",
        ]]);
        assert_eq!(parse_worktree_with_branch(&out, "refs/heads/feature"), None);
    }

    #[test]
    fn worktree_branch_without_worktree_line_is_none() {
        assert_eq!(
            parse_worktree_with_branch("branch refs/heads/feature\0\0", "refs/heads/feature"),
            None
        );
    }

    #[test]
    fn shell_quote_leaves_plain_words() {
        assert_eq!(shell_quote("refs/heads/feature"), "refs/heads/feature");
        assert_eq!(
            shell_quote("--format=%(upstream)"),
            "'--format=%(upstream)'"
        );
        assert_eq!(shell_quote("HEAD^{tree}"), "'HEAD^{tree}'");
    }

    #[test]
    fn shell_quote_quotes_spaces_quotes_and_empty() {
        assert_eq!(shell_quote("a b"), "'a b'");
        assert_eq!(shell_quote("it's"), r"'it'\''s'");
        assert_eq!(shell_quote(""), "''");
    }

    #[test]
    fn trace_shows_dir_env_and_args() {
        let git = Git::new("/my repo");
        assert_eq!(
            git.trace(
                &["branch", "-d", "feature"],
                &[("GIT_AUTHOR_NAME", "git-safe-delete")]
            ),
            "GIT_AUTHOR_NAME=git-safe-delete git -C '/my repo' branch -d feature"
        );
    }

    #[test]
    fn upstream_on_a_remote() {
        assert_eq!(
            parse_upstream("refs/remotes/origin/main origin/main"),
            Some((
                "refs/remotes/origin/main".to_owned(),
                "origin/main".to_owned()
            ))
        );
    }

    #[test]
    fn upstream_that_is_a_local_branch() {
        // `git branch --track feature main` (branch.feature.remote = .)
        assert_eq!(
            parse_upstream("refs/heads/main main"),
            Some(("refs/heads/main".to_owned(), "main".to_owned()))
        );
    }

    #[test]
    fn no_upstream() {
        assert_eq!(parse_upstream(""), None);
        // The same output without the trim.
        assert_eq!(parse_upstream(" "), None);
    }

    #[test]
    fn remote_head_is_the_branch_name() {
        assert_eq!(
            parse_remote_head("origin", "refs/remotes/origin/main").unwrap(),
            "main"
        );
    }

    #[test]
    fn remote_head_branch_can_have_slashes() {
        assert_eq!(
            parse_remote_head("origin", "refs/remotes/origin/release/2.0").unwrap(),
            "release/2.0"
        );
    }

    #[test]
    fn remote_head_remote_can_have_slashes() {
        assert_eq!(
            parse_remote_head("up/stream", "refs/remotes/up/stream/main").unwrap(),
            "main"
        );
    }

    #[test]
    fn remote_head_of_a_different_remote_is_an_error() {
        // "origin" is a prefix of "origin-fork", but not a path prefix.
        let err = parse_remote_head("origin", "refs/remotes/origin-fork/main").unwrap_err();
        assert!(
            err.to_string()
                .contains("points outside `refs/remotes/origin/`"),
            "{err}"
        );
        assert!(parse_remote_head("origin", "refs/heads/main").is_err());
        assert!(parse_remote_head("origin", "refs/remotes/origin/").is_err());
    }
}
