# git-safe-delete: Rust rewrite

## Context

`git branch -d foo` refuses to delete `foo` once it's been **squash-merged**
(GitHub/GitLab's default PR merge style), because git only recognizes regular
merges and fast-forwards, not squash commits — squashing loses the parent
link `-d` relies on.  The repo has a rough, unverified Babashka draft
(`git-safe-delete`) that sketches the idea but has real bugs (commands built
as single shell strings passed to `babashka.process/sh`, which does not split
them into argv the way the author intended; a broken retry branch in
`shell-remote-default-branch` that calls `sh` with no command at all; the
remote-mode merge check compares the *local* branch's content instead of what's
actually on the remote).  The goal is a correct, well-tested Rust CLI that
replaces it: safely delete a local branch that's merged (regular or squash)
into HEAD, and — via `--remote <name>` — safely delete a branch on a remote
that's merged into *that remote's* default branch, with a `--dry-run` mode
that performs every check but no mutation.

Decisions confirmed with the user:
- `--remote <name>` **replaces** local-mode for that invocation: it checks
  and, if safe, deletes the branch on the remote only.  It does not also touch
  the local branch.  (Run the tool twice — with and without `--remote` — to
  clean up both.)
- Remote-mode merge checks compare the **remote-tracking ref**
  (`<remote>/<branch>`) against `<remote>/<default>`, not the local branch —
  fixing the bug noted above.
- Remote-mode fetches first (`git fetch <remote> --prune`) so the check
  reflects the real state of the remote, including in `--dry-run`.
- Ship a `flake.nix` (devShell + package) alongside the Cargo project,
  following this user's usual flake-utils/nix-systems conventions.

## Architecture

All git interaction goes through the real `git` binary via
`std::process::Command`, invoked with argv arrays (never a shell string) —
this alone fixes the draft's quoting/splitting bug and sidesteps any shell
injection risk.  Two reasons to shell out rather than use `git2`/libgit2
bindings: (1) remote push requires whatever auth the user already has working
(SSH agent, credential helpers, HTTPS tokens) — reimplementing that via
libgit2 credential callbacks is a lot of fragile surface for no benefit; (2)
it mirrors exactly what a human running `git` by hand would see, which is
easy to reason about and to test against real scratch repos.

### Squash-merge detection

Given a branch ref `B` and a target ref `T` (HEAD locally, or
`<remote>/<default>` remotely):

1. **Regular merge**: `git merge-base --is-ancestor B T`.  If it succeeds, `B`
   is already fully contained in `T` — this is the same check `git branch -d`
   itself uses.
2. **Squash merge** (only checked if step 1 fails):
   - `merge_base = git merge-base B T`
   - Create a detached, unreferenced commit object whose tree is `B`'s tree
     but whose parent is `merge_base`:
     `git commit-tree B^{tree} -p merge_base -m _` → this commit's diff
     against its parent is exactly "the changes `B` introduced", independent
     of anything else that happened on `T` since.
   - `git cherry T <synthetic-commit>`: this compares the synthetic commit's
     patch-id against the patch-id of every commit unique to `T` since the
     merge-base.  A `-`-prefixed result means some commit on `T` (e.g. a
     squash-merge commit) has an equivalent patch — i.e. `B` was squashed in.
     A `+` or empty result means it wasn't.
   - This is the standard technique used by tools like `git-delete-squashed`;
     it's robust to unrelated commits landing on `T` before or after the
     squash, unlike a plain `git diff T...B` emptiness check (which is what
     the Babashka draft attempted, and which breaks as soon as `T` moves).
   - The synthetic commit is a loose object, never referenced by a branch or
     tag — nothing points to it, so it's ordinary git garbage, cleaned up by
     any future `git gc`.

Because `git branch -d` itself has no idea about squash merges, it will
*refuse* a branch that our own check has proven safe.  So the deletion step
uses `git branch -d` when step 1 (regular merge) succeeded, deferring to
git's own judgment, and only falls back to `git branch -D` (force) when we
independently proved a squash merge ourselves.  Remote deletion has no
`-d`/`-D` distinction — it's just `git push <remote> --delete <branch>`,
gated entirely by our own check.

### CLI

```
git-safe-delete [-C <path>] [--remote <name>] [-n|--dry-run] <branch>
```

- `<branch>`: required positional, plain branch name (never `remote/branch`).
- `-C <path>`: like `git -C`; defaults to the current directory.  Exists both
  as a normal git-style convenience and so integration tests never have to
  mutate the test process's cwd (which is a shared, non-parallel-safe global).
- `--remote <name>`: switch to remote mode as described above.
- `-n`/`--dry-run`: run every check, print what would happen (including
  *why* something can't be deleted), but skip `git branch -d/-D` and
  `git push --delete`.  Fetching still happens in dry-run (fetch is
  non-destructive to branches — it only updates remote-tracking refs — and
  skipping it would make dry-run's answer unreliable).
- Exit code 0 on a real or would-be deletion, 1 on any refusal or error,
  mirroring `git branch -d`.

## File layout

```
Cargo.toml
flake.nix                # devShell (cargo/rustc/clippy/rustfmt/git) + package output
src/
  main.rs                 # entry point: parse Cli, call delete::run, map Result to exit code
  cli.rs                  # clap::Parser struct
  git.rs                   # run_git() argv-based subprocess wrapper + typed helpers:
                            #   branch_exists, rev_parse, default_branch_for_remote
                            #   (symbolic-ref, falling back to `remote set-head --auto`),
                            #   fetch_prune, delete_local_branch(force: bool),
                            #   delete_remote_branch
  merge_check.rs           # MergeStatus { NotMerged, RegularMerged, SquashMerged }
                            #   check(repo_dir, branch_ref, target_ref) -> Result<MergeStatus>
                            #   implements the algorithm above
  delete.rs                # run(cli) -> Result<Outcome>: local vs remote branching,
                            #   dry-run messaging, orchestrates git.rs + merge_check.rs
tests/
  common/mod.rs             # scratch-repo helpers (tempfile-backed): init_repo, commit,
                            #   create_branch, squash_merge_via_bare_remote, etc.
  local.rs                  # local-mode scenarios via assert_cmd against the built binary
  remote.rs                 # remote-mode scenarios, using a real `git init --bare` temp dir
                            #   as the remote (all filesystem-local, no network needed)
```

Reused/replaced: the existing `git-safe-delete` Babashka script at the repo
root is superseded by this project; once the Rust binary is verified working
it will be removed (or renamed) so there's only one `git-safe-delete` in the
tree — flagged here rather than done silently, since it's the user's file.

## Testing strategy

Integration tests build real temp git repos (via `tempfile`) and drive the
compiled binary through `assert_cmd`, using `-C <tempdir>` so tests run in
parallel safely.  Scenario matrix:

**Local mode**
1. Branch doesn't exist → error, non-zero exit.
2. Branch fast-forward/regular-merged into HEAD → deleted (via `-d`).
3. Branch squash-merged into HEAD, with unrelated commits both before *and*
   after the squash commit on HEAD's branch → deleted (via `-D`), proving the
   patch-id approach over a naive diff-emptiness check.
4. Branch diverged / not merged at all → refused, branch still exists.
5. Branch is the currently checked-out branch → real `git branch -d/-D`
   refusal is surfaced as an error (no special-casing needed; git's own
   safety net applies since we always invoke the real command for the
   destructive step).
6. Branch identical to HEAD (no unique commits) → trivially deletable.
7. Each of the above repeated with `--dry-run`: branch still exists
   afterward, exit code matches what a real run would produce, message
   explains the reasoning.

**Remote mode**
8. Remote or remote branch doesn't exist → error.
9. Remote's `refs/remotes/<remote>/HEAD` symref is unset (common for a
   manually-`git remote add`ed repo, as opposed to a clone) → falls back to
   `git remote set-head --auto` and succeeds.
10. Remote branch regular-merged into remote default branch → deleted via
    push.
11. Remote branch squash-merged into remote default branch → deleted via
    push.
12. Remote branch not merged → refused, still exists on remote.
13. Local branch has unpushed commits that make it *look* unmerged, but the
    actual remote-tracking ref *is* merged → deletion proceeds (proves the
    fix of checking `<remote>/<branch>`, not the local branch).
14. Remote default branch has a non-default name (e.g. `trunk`) → resolved
    correctly, not hardcoded to `main`/`master`.
15. `--dry-run` variants of 10–12: remote branch still exists afterward, no
    push attempted.

A few `merge_check.rs` cases (e.g. the patch-id equivalence itself) also get
direct unit tests against scratch repos, without going through the CLI, for
faster iteration.

## Verification

- `cargo test` (unit + integration suites above)
- `cargo clippy --all-targets` and `cargo fmt --check`
- `nix flake check` (validates the flake, builds the package)
- Manual smoke test: create a throwaway repo, actually squash-merge a branch
  by hand, run `git-safe-delete` on it with and without `--dry-run`, confirm
  behavior matches `git branch -d` for the non-squash cases.
