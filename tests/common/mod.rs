//! Scratch git repositories for the integration tests.  Every git command
//! runs with the user's and the system's git config hidden, so the tests do
//! not depend on the machine.

#![allow(dead_code)]

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use tempfile::TempDir;

/// Environment variables that could point git somewhere else.
const LEAKY_ENV: [&str; 9] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_COMMON_DIR",
    "GIT_AUTHOR_NAME",
    "GIT_AUTHOR_EMAIL",
    "GIT_COMMITTER_NAME",
    "GIT_COMMITTER_EMAIL",
];

fn isolate(cmd: &mut Command) {
    for var in LEAKY_ENV {
        cmd.env_remove(var);
    }
    cmd.env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0");
}

/// Run git in `dir` as the fixture author.  Panic on failure.
pub fn git(dir: &Path, args: &[&str]) -> String {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(dir).args(args);
    isolate(&mut cmd);
    cmd.env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.com");
    let out = cmd.output().expect("cannot run git");
    assert!(
        out.status.success(),
        "git {args:?} in {} failed: {}",
        dir.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// Is `refname` present in the repository at `dir`?
pub fn has_ref(dir: &Path, refname: &str) -> bool {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(dir)
        .args(["rev-parse", "--verify", "--quiet", refname]);
    isolate(&mut cmd);
    cmd.output().expect("cannot run git").status.success()
}

pub fn has_branch(dir: &Path, branch: &str) -> bool {
    has_ref(dir, &format!("refs/heads/{branch}"))
}

/// The binary under test, run in `dir`.  It gets no git identity, which
/// proves that the synthetic commit does not need one.
pub fn bin(dir: &Path) -> assert_cmd::Command {
    let mut std_cmd = Command::new(env!("CARGO_BIN_EXE_git-safe-delete"));
    isolate(&mut std_cmd);
    let mut cmd = assert_cmd::Command::from_std(std_cmd);
    cmd.arg("-C").arg(dir);
    cmd
}

/// Repository formats to run a scenario in.
#[derive(Debug, Clone, Copy)]
pub enum Format {
    Default,
    /// SHA-256 objects.
    Sha256,
    /// SHA-256 objects and reftable refs.  Needs git 2.45 or later.
    Sha256Reftable,
}

impl Format {
    fn init_args(self) -> &'static [&'static str] {
        match self {
            Format::Default => &[],
            Format::Sha256 => &["--object-format=sha256"],
            Format::Sha256Reftable => &["--object-format=sha256", "--ref-format=reftable"],
        }
    }

    /// Can the git on PATH make a repository in this format?  The minimum
    /// supported git (2.43) has no reftable.
    pub fn is_supported(self) -> bool {
        let tmp = TempDir::new().expect("cannot make temp dir");
        let mut cmd = Command::new("git");
        cmd.arg("init")
            .arg("--quiet")
            .args(self.init_args())
            .arg(tmp.path());
        isolate(&mut cmd);
        cmd.output().expect("cannot run git").status.success()
    }

    /// For a test in this format: true, or false after a note on stderr
    /// that the test is skipped.
    pub fn check_supported(self) -> bool {
        let supported = self.is_supported();
        if !supported {
            eprintln!("skipped: this git cannot make a {self:?} repository");
        }
        supported
    }
}

pub struct Repo {
    _tmp: TempDir,
    pub work: PathBuf,
    /// A bare repository that `work` has as `origin`, when made with
    /// [`Repo::with_remote`].
    pub remote: Option<PathBuf>,
}

impl Repo {
    /// A repository on `default_branch` with one commit.
    pub fn new(default_branch: &str) -> Self {
        Self::new_with_format(default_branch, Format::Default)
    }

    pub fn new_with_format(default_branch: &str, format: Format) -> Self {
        let tmp = TempDir::new().expect("cannot make temp dir");
        let work = tmp.path().join("work");
        fs::create_dir(&work).unwrap();
        let mut args = vec!["init", "--quiet", "-b", default_branch];
        args.extend_from_slice(format.init_args());
        git(&work, &args);
        let repo = Self {
            _tmp: tmp,
            work,
            remote: None,
        };
        repo.commit("README", "hello\n", "Initial commit");
        repo
    }

    /// Like [`Repo::new`], plus a bare `origin` whose default branch is
    /// `default_branch`.  The remote is added with `git remote add` and
    /// pushed to, so `refs/remotes/origin/HEAD` is not set.
    pub fn with_remote(default_branch: &str) -> Self {
        Self::with_remote_and_format(default_branch, Format::Default)
    }

    pub fn with_remote_and_format(default_branch: &str, format: Format) -> Self {
        let mut repo = Self::new_with_format(default_branch, format);
        let remote = repo._tmp.path().join("remote.git");
        fs::create_dir(&remote).unwrap();
        let mut args = vec!["init", "--quiet", "--bare", "-b", default_branch];
        args.extend_from_slice(format.init_args());
        git(&remote, &args);
        git(
            &repo.work,
            &["remote", "add", "origin", remote.to_str().unwrap()],
        );
        git(
            &repo.work,
            &["push", "--quiet", "-u", "origin", default_branch],
        );
        repo.remote = Some(remote);
        repo
    }

    /// Add a second bare remote `name` (for example a fork's `upstream`)
    /// and push `branch` to it.  Return its path.
    pub fn add_bare_remote(&self, name: &str, branch: &str) -> PathBuf {
        let path = self._tmp.path().join(format!("{name}.git"));
        fs::create_dir(&path).unwrap();
        git(&path, &["init", "--quiet", "--bare", "-b", branch]);
        self.git(&["remote", "add", name, path.to_str().unwrap()]);
        self.git(&["push", "--quiet", name, branch]);
        path
    }

    pub fn remote(&self) -> &Path {
        self.remote.as_deref().expect("repo has no remote")
    }

    pub fn git(&self, args: &[&str]) -> String {
        git(&self.work, args)
    }

    /// Write `content` to `file` and commit it.
    pub fn commit(&self, file: &str, content: &str, message: &str) {
        fs::write(self.work.join(file), content).unwrap();
        self.git(&["add", "--", file]);
        self.git(&["commit", "--quiet", "-m", message]);
    }

    pub fn checkout(&self, branch: &str) {
        self.git(&["checkout", "--quiet", branch]);
    }

    pub fn new_branch(&self, branch: &str) {
        self.git(&["checkout", "--quiet", "-b", branch]);
    }

    /// Squash-merge `branch` into the current branch as one commit.
    pub fn squash_merge(&self, branch: &str) {
        self.git(&["merge", "--quiet", "--squash", branch]);
        self.git(&["commit", "--quiet", "-m", &format!("Squash {branch}")]);
    }

    /// Rebase-merge `branch` into the current branch: copy each of its
    /// commits on top, with new hashes.
    pub fn rebase_merge(&self, branch: &str) {
        self.git(&["cherry-pick", &format!("HEAD..{branch}")]);
    }

    /// Make `feature` from `base` with two commits, then go back to `base`.
    pub fn feature_branch(&self, base: &str, feature: &str) {
        self.new_branch(feature);
        self.commit("feature.txt", "one\n", "Feature part 1");
        self.commit("feature.txt", "one\ntwo\n", "Feature part 2");
        self.checkout(base);
    }

    pub fn has_branch(&self, branch: &str) -> bool {
        has_branch(&self.work, branch)
    }

    pub fn remote_has_branch(&self, branch: &str) -> bool {
        has_branch(self.remote(), branch)
    }

    pub fn bin(&self) -> assert_cmd::Command {
        bin(&self.work)
    }
}
