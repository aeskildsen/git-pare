# git-pare

> Note: Alpha-stage software

git-pare cleans up the stale branches in all your repositories at once. Point it at a folder such as `~/src`. It finds the repositories below it, and shows the local branches whose changes are already on the default branch. With `--delete`, it deletes them.

`git branch --merged` finds only true merges. When a forge squash-merges or rebase-merges a pull request, the branch stays in its list. git-pare also finds a branch after a rebase or a squash merge, and the lower branches of a stack after a squash merge of the top branch. It does not need an upstream branch, and it can also check the branches on the remote `origin`.

git-pare shows branches and changes nothing until you add `--delete`. It never deletes the default branch, `main`, `master`, `trunk` or `develop`. It does not delete a branch that is checked out, unless you add `--switch` and the worktree has no uncommitted change. See [What git-pare never deletes](#what-git-pare-never-deletes).

![git-pare lists the stale branches of a repository and deletes them](demo/basic.gif)

```console
$ git pare ~/src
engine  ~/src/engine
  fix-release  rebased   9 days ago

notes  ~/src/notes
  add-index  merged  2 months ago

site  ~/src/site
  redesign  squashed  6 weeks ago

3 stale branches in 3 of 8 repositories. Run with --delete to remove them.

$ git pare --delete ~/src/site
site  ~/src/site
  deleted  redesign  squashed  was 3f9c2a1b7e

Deleted 1 branch.
```

## Install

The shell installer works on Linux and macOS. It puts `git-pare` in `~/.cargo/bin`:

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/aeskildsen/git-pare/releases/latest/download/git-pare-installer.sh | sh
```

On Windows, use PowerShell:

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/aeskildsen/git-pare/releases/latest/download/git-pare-installer.ps1 | iex"
```

The [releases page](https://github.com/aeskildsen/git-pare/releases) also has an archive for each system. The Linux binaries need glibc 2.35 or later.

With a Rust toolchain (version 1.95 or later), use this command:

```sh
cargo install --locked git-pare
```

With Nix (Linux and Apple silicon), use this command:

```sh
nix profile install github:aeskildsen/git-pare
```

`git pare --version` shows the installed version.

[CHANGELOG.md](CHANGELOG.md) lists the changes in each release.

`git pare --help` opens a manual page, and git needs the page for this. The Nix package installs it. After another way to install, install the page by hand: `git pare --man | install -D /dev/stdin ~/.local/share/man/man1/git-pare.1`. Without the page, `git pare -h` shows the help text, and `git-pare --help` always works.

## Use

```
git pare [OPTIONS] [PATHS]...
```

Each path is a repository or a directory. git-pare searches a directory for repositories, to a depth of 2 levels. The default path is the current directory.

git-pare reads only the local refs. Use `--fetch`, or run `git fetch` before git-pare, to get the latest state of the remote.

![git-pare over a folder of repositories, with --fetch --remotes, and --delete --switch](demo/advanced.gif)

| Option | Function |
|---|---|
| `-d`, `--delete` | Delete the branches that git-pare finds. git-pare does not delete a branch that is checked out in a worktree. |
| `-s`, `--switch` | With `--delete`: if the branch of the worktree at the path is stale, switch to the base branch first, then delete the stale branch. See [Switch away from a stale branch](#switch-away-from-a-stale-branch). |
| `-f`, `--fetch` | Run `git fetch origin` in each repository before the check. See [Fetch first](#fetch-first). |
| `-r`, `--remotes` | Also check the branches of the remote `origin`. With `--delete`, delete them on the remote. |
| `-b`, `--base <BRANCH>` | Compare with this branch, not with the default branch. |
| `--protect <NAMES>` | Never delete the branches that match these names. See [Protected branches](#protected-branches). |
| `--unprotect <NAMES>` | Allow git-pare to delete branches that it protects without this option. See [Protected branches](#protected-branches). |
| `--depth <N>` | Search for repositories to this number of directory levels. The default is 2. |
| `--color <WHEN>` | `auto`, `always` or `never`. The default is `auto`. |

### The default branch

git-pare uses the branch that `origin/HEAD` points to. If `origin/HEAD` does not exist, git-pare uses the first of `main`, `master` and `trunk` that exists. If none of them exists, use `--base`.

A branch is stale if the local default branch contains its changes. It is also stale if `origin/<default>` contains them. After a merge on the forge, the local default branch is frequently behind the remote.

### Protected branches

git-pare never deletes, and does not show, these branches: the default branch, and the branches `main`, `master`, `trunk` and `develop`. This is also true for the same branch on the remote with `--remotes`. A branch that is merged into another branch often is a long-lived branch, for example `develop` after a release, or `main` when you compare with `--base develop`. The branch of `--base` is never shown.

`--protect` adds names. A name can have `*` for any characters (also `/`) and `?` for one character. Separate names with a comma: `--protect 'release/*,hotfix-?'`.

`--unprotect` takes names out of the list above, if you do want git-pare to delete them: `--unprotect develop`. A name from `--protect` stays protected, also if `--unprotect` has it.

git-pare also keeps a branch that a rebase or a bisect works on, in the repository or in a linked worktree, as it keeps a checked-out branch. During a rebase, HEAD is a commit and not the branch.

### Shallow and partial clones

In a shallow clone, the history is cut. A branch whose commits are all inside the history that git has is checked as usual. For a branch that reaches past the cut, git-pare cannot show that its change is on the default branch, so it does not show the branch. In a partial clone (`git clone --filter=...`), git-pare needs file contents that git did not download to check a rebased or squashed branch. When it needs them, it stops with an error for the repository and deletes nothing. A branch that is plainly merged, with its tip in the history of the default branch, needs no file contents and is shown as usual. `git fetch --refetch` or a full clone solves the error.

### Output

On a terminal, git-pare shows the branches in groups by repository. Each group has a heading with the name and the path of the repository. A line at the end gives the totals. With `--delete`, a group also shows each checked-out branch that git-pare did not delete. If `--switch` can delete such a branch, the line at the end tells you.

In a pipe, git-pare writes one branch on each line, with a tab between the fields. The fields are the repository, the branch, the result and the age of the last commit. With `--delete`, git-pare writes one line for each deleted branch with these fields: `deleted`, the repository, the branch, the result, the commit to restore the branch, and the word `no-commits` if the branch had no commits of its own (otherwise the field is empty). A switch made by `--switch` is a line with `switched`, the repository and the branch that it switched to. A checked-out branch that git-pare did not delete gets a message on stderr. Use the pipe format in scripts.

On a terminal, git-pare uses colour. `--color never` or the `NO_COLOR` environment variable turns the colour off. `--color always` uses colour and the terminal layout also in a pipe, for example `git pare --color always | less -R`.

Errors go to stderr. The exit status is 0 if all checks and deletions are successful. It is 1 if an error occurs, and 2 if a path is not a directory.

### Fetch first

A pull request can merge on the forge while a feature branch is still checked out and the local default branch is behind. git-pare then cannot see the merge until `origin/<default>` has the new commits. With `--fetch`, git-pare runs `git fetch origin` in each repository before the check. Your SSH and credential configuration apply, and git-pare needs the `git` command.

The fetch changes only the remote-tracking refs. It does not move or pull a local branch, and it does not prune. git-pare skips a repository that has no remote `origin`. If a fetch fails (for example, no network), git-pare shows the error, checks with the refs from the last fetch, and exits with status 1. git-pare does not ask for a password.

`--fetch --delete --switch` handles the case in one command: git-pare fetches, sees that the checked-out branch is merged, switches to the local default branch and deletes the branch. The local default branch stays behind `origin/<default>`. Run `git pull` after this.

### Delete on the remote

`--remotes --delete` deletes the branches on the remote with `git push`. Your SSH and credential configuration apply. For this function and for `--switch`, git-pare needs the `git` command.

Each deletion has a lease on the commit that git-pare checked. If a person pushed to the branch after your last fetch, the remote does not delete the branch. git-pare then shows an error.

### Switch away from a stale branch

Without `--switch`, git-pare does not delete a stale branch that is checked out. With `--delete --switch`, git-pare does `git switch` to the base branch in the worktree at the path, and then deletes the stale branch. The base branch is the local default branch, or the branch of `--base`. git-pare does not pull the base branch.

git-pare does not switch, and keeps the branch, in these conditions:

- The worktree has changes that are not committed, staged or not staged. `git switch` would move them to the base branch. Untracked files do not stop the switch, because `git switch` stops by itself if a file would be overwritten.
- A merge, rebase, cherry-pick, revert, bisect or `git am` is in progress.
- The base branch is not a local branch.
- `git switch` fails, for example because the base branch is checked out in a different worktree.

The output tells the reason. git-pare does not switch a linked worktree of the repository at the path. A stale branch that is checked out in a linked worktree stays.

### Restore a branch

For each deleted branch, git-pare shows the last commit. To restore the branch, use this command:

```sh
git branch <name> <commit>
```

## How git-pare finds a stale branch

git-pare does four checks, in this sequence:

1. **merged**: The default branch contains the last commit of the branch. A new branch without commits also gets this result, and git-pare says "no commits of its own" for it, also when `--delete --switch` switches away from it and deletes it.
2. **rebased**: Each commit on the branch has a commit with the same patch-id on the default branch. A rebase merge or a cherry-pick gives this result.
3. **squashed**: The full change of the branch has the same patch-id as one commit on the default branch. A squash merge gives this result.
4. **stacked**: The branch is a lower part of a branch with one of the results above: its last commit is an ancestor of the last commit of that branch. A stack of pull requests gives this result when only the top one is squash-merged. git-pare also makes sure that the upper branch still has the change of the lower branch: no later commit of the upper branch touches a line that the lower branch added or the place where it removed lines. If a file is not a regular text file, it must be the same in both branches. If git-pare is not sure, it does not show the lower branch.

A patch-id is a hash of a change. It includes the file mode and the exact lines, also whitespace, because the indentation has a meaning in some files. It does not include line numbers. Thus, a change keeps its patch-id when it moves to a different parent commit. git-pare calculates its own patch-ids. They are not the same as the ids of `git patch-id`.

git-pare can miss a stale branch. For example, if a person fixed a conflict in the squash commit, the patch-ids are different. If the lines around a change are the same at another place of the file, git-pare uses more context lines (up to 48). If the place is still not clear, the change has no patch-id, because it could be at the other place. git-pare does not show a branch that has a change that is not on the default branch.

## What git-pare never deletes

- A branch whose changes are not on the default branch. The checks prove that a change is there. If they cannot prove it, git-pare does not show the branch. Because of this, git-pare can miss a stale branch (for example, after a conflict fix in the squash commit), but it must not show a branch with work that is not on the default branch. The tests have a case for each way that this can fail, for example a different indentation, a different file mode, and a later commit that replaced a change.
- The default branch, `main`, `master`, `trunk` and `develop`, local and on the remote. Use `--protect` and `--unprotect` to change this. See [Protected branches](#protected-branches).
- A branch that is checked out in a worktree, or that a rebase or a bisect works on. With `--switch`, git-pare can switch away from a clean worktree first.
- A branch on the remote that someone pushed to after your last fetch.

git-pare shows the last commit of each branch that it deletes, so you can restore it.

### What git-pare does not check

git-pare does not check whether a change is still there after later commits on the default branch. If a squash merge was reverted on the default branch, the branch is still stale: its change was on the default branch, and the revert is a later change like any other. The same is true if a later commit rewrote the change, for example in a translation. The branch is in the history of the default branch, and you can restore it from the commit that git-pare shows.

## Compared with git-trim

[git-trim](https://github.com/foriequal0/git-trim) solves the same problem for one repository, with an interactive prompt. In December 2026, the differences are:

| | git-pare | git-trim |
|---|---|---|
| Repositories | A whole folder tree in one run, in parallel | One repository |
| Which branches | Every local branch, with no upstream needed | Built around branches that have an upstream |
| Default action | Shows the branches; `--delete` deletes | Deletes after a question; `--dry-run` shows |
| Checked-out branch | `--switch` can switch away and delete it | Keeps it |
| Several base branches (git-flow), fork workflows, stray branches | No: one default branch, and the remote `origin` | Yes |
| Scripting | Tab-separated output in a pipe | Interactive |
| Build | Pure Rust (`gix`), no OpenSSL | `git2`, needs OpenSSL to build on Unix |

Use git-trim for git-flow with several base branches or for a fork workflow. Use git-pare to clean up many repositories at once, or when the branches have no upstream.

## AI usage in the development of git-pare

The source code for git-pare is primarily written by AI agents. To ensure consistent performance, the following mechanisms are in place:

- A battery of integration tests that make scratch repositories with the git CLI.
- A benchmark (`bench/run.sh`) that checks the result of four kinds of test branch (merged, rebased, squashed and open) on real FOSS project repositories, and measures the time. See [DEVELOPING.md](DEVELOPING.md).
- Read-only behaviour is the default.
- Branches with certain names are protected.
- The commit of each deleted branch is printed.

If git-pare shows or deletes a branch whose work is not on the default branch, that is a bug. Please raise an issue with the commands that make it happen.

## Performance

git-pare uses gitoxide (`gix`). It checks the repositories in parallel.

The time for a repository increases with the size of the history of the default branch, and with the number of commits since the oldest branch started. A repository with new branches takes some milliseconds.

Measured on one laptop, with 16 test branches in each repository, up to 10,000 commits old:

| Repository | Commits | git-pare | git-trim |
|---|---|---|---|
| Home Assistant frontend | 24,000 | 1.1 s (1.6 s without a commit-graph) | 3.2 s (3.6 s without) |
| Home Assistant core | 126,000 | 3.8 s (22 s without a commit-graph) | 12.5 s (15.9 s without) |
| Linux kernel | 1,500,000 | 230 s (510 s without a commit-graph) | 48 min (44 min without) |

These measurements are local and the tools do different work, so read them as an order of magnitude. Without a commit-graph, git-trim is faster than git-pare in Home Assistant core. [`DEVELOPING.md`](DEVELOPING.md) has the whole table, the versions and the limits.

A commit-graph makes git-pare faster, most for old branches in a repository with many commits. git writes a commit-graph during maintenance.

A new clone has no commit-graph, and git writes one only during maintenance, which can take a long time to start in a small or new clone. To write one now, use this command:

```sh
git commit-graph write --reachable
```

To keep the commit-graph up to date, use `git maintenance start` in the repository. If git-pare checks more than 5000 commits in a repository without a commit-graph, it shows this advice on stderr.

## Documentation

- [`CHANGELOG.md`](CHANGELOG.md): the changes in each release
- [`DEVELOPING.md`](DEVELOPING.md): the toolchain, the `just` recipes, the tests, the release and the benchmark
- [`CONTRIBUTING.md`](CONTRIBUTING.md): how to contribute

## Licence

MIT
