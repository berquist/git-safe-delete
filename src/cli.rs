use std::path::PathBuf;

use clap::{ArgGroup, Parser};

/// Delete a branch only if it is merged (regular or squash) into HEAD, or,
/// with --remote, into the remote's default branch.
#[derive(Debug, Parser)]
#[command(
    version,
    about,
    after_long_help = "Needs git 2.43 or later.",
    group(ArgGroup::new("which").required(true).args(["branch", "all"])),
)]
pub struct Cli {
    /// Run as if git was started in <PATH>.
    #[arg(short = 'C', value_name = "PATH", default_value = ".")]
    pub dir: PathBuf,

    /// Delete the branch on this remote instead of the local branch.  The
    /// check uses <REMOTE>/<BRANCH> and the remote's default branch, after a
    /// fetch.
    #[arg(long, value_name = "REMOTE")]
    pub remote: Option<String>,

    /// Check against this branch instead of HEAD (or, with --remote, the
    /// remote's default branch).  <INTO> is <REMOTE>/<BRANCH>, such as
    /// `upstream/devel`, which is fetched first, a local branch, or HEAD.
    /// The default comes from the git config key `safe-delete.into`.
    #[arg(long, value_name = "INTO")]
    pub into: Option<String>,

    /// Do every check, but do not delete anything.
    #[arg(short = 'n', long)]
    pub dry_run: bool,

    /// Print each git command to stderr before it runs.
    #[arg(short = 'v', long)]
    pub verbose: bool,

    /// Check every local branch (or, with --remote, every branch on the
    /// remote) instead of one, and delete each one that is merged.  Use it
    /// with --dry-run first to see the list.
    #[arg(long)]
    pub all: bool,

    /// The branch name (for example `feature`, not `origin/feature`).
    pub branch: Option<String>,
}
