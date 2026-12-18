# git-pare

git-pare cleans up stale branches in all your git repositories at once, including the squash-merged and rebased ones that `git branch --merged` misses.

![git-pare lists the stale branches of a repository and deletes them](demo/basic.gif)

- **Many repositories at once.** Point it at a folder such as `~/src`. It finds the repositories below it.
- **More than `git branch --merged`.** It finds merged, rebased and squash-merged branches, and the lower branches of a stack of pull requests. The branches need no upstream.
- **Safe by default.** It shows branches and changes nothing until you add `--delete`. It never deletes a branch whose changes are not on the default branch. It prints the last commit of each deleted branch, so you can restore it.
- **Fast.** One second for a repository with 24,000 commits, under four seconds for 126,000. See [Speed](#speed).

## Install

git-pare is alpha software. Options and output can change before version 1.0.

On Linux and macOS:

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/aeskildsen/git-pare/releases/latest/download/git-pare-installer.sh | sh
```

On Windows, in PowerShell:

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/aeskildsen/git-pare/releases/latest/download/git-pare-installer.ps1 | iex"
```

With a Rust toolchain (version 1.95 or later):

```sh
cargo install --locked git-pare
```

With Nix (Linux and Apple silicon):

```sh
nix profile install github:aeskildsen/git-pare
```

The [releases page](https://github.com/aeskildsen/git-pare/releases) also has an archive for each system. The Linux binaries need glibc 2.35 or later.

`git pare --version` shows the version. [CHANGELOG.md](CHANGELOG.md) lists the changes.

`git pare --help` needs the manual page. The Nix package installs it. After another install, run `git pare --man | install -D /dev/stdin ~/.local/share/man/man1/git-pare.1`. Without the page, use `git pare -h` or `git-pare --help`.

## Use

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

A path is a repository or a folder. git-pare looks two folder levels down for repositories. Without a path, it uses the current folder.

git-pare reads only your local copy of the remote. Add `--fetch` to get the newest state first.

![git-pare over a folder of repositories, with --fetch --remotes, and --delete --switch](demo/advanced.gif)

| Option | What it does |
|---|---|
| `-d`, `--delete` | Delete the stale branches. |
| `-s`, `--switch` | With `--delete`: if the checked-out branch is stale, switch to the default branch first. |
| `-f`, `--fetch` | Run `git fetch origin` first. |
| `-r`, `--remotes` | Also check the branches on `origin`. With `--delete`, delete them there. |
| `-b`, `--base <BRANCH>` | Compare with this branch, not with the default branch. |
| `--protect`, `--unprotect` | Add names to the list of branches that are never deleted, or take names out. |
| `--depth <N>` | How many folder levels to search. The default is 2. |
| `--color <WHEN>` | `auto`, `always` or `never`. |

To restore a deleted branch, use the commit that git-pare printed:

```sh
git branch <name> <commit>
```

[USAGE.md](USAGE.md) has the details: every option, the output for scripts, and shallow and partial clones.

## What git-pare never deletes

- A branch whose changes are not on the default branch. If git-pare is not sure, it does not show the branch.
- The default branch, `main`, `master`, `trunk` and `develop`, on your computer and on the remote. `--protect` adds names.
- A branch that is checked out, or that a rebase or bisect is using. `--switch` can leave a checked-out branch first, if you have no uncommitted changes.
- A branch on the remote that someone pushed to after your last fetch.

git-pare can miss a stale branch. It must not show a branch with work that is not on the default branch. The tests have a case for each way that this can go wrong.

git-pare does not check what happened to a change later. If a squash merge was reverted, the branch still counts as stale. You can restore it from the printed commit.

## How git-pare finds a stale branch

git-pare compares changes, not commit ids. It does four checks:

1. **merged**: the default branch has the last commit of the branch.
2. **rebased**: each commit of the branch has a twin on the default branch with the same change. A rebase merge or a cherry-pick gives this.
3. **squashed**: the whole change of the branch is one commit on the default branch. A squash merge gives this.
4. **stacked**: the branch is the lower part of a branch with one of these results. A stack of pull requests gives this when only the top one is squash-merged.

[USAGE.md](USAGE.md) has the details.

## Compared with other tools

**`git branch --merged`** finds only true merges. When GitHub or GitLab squash-merges or rebase-merges a pull request, the branch stays in its list. It also checks one repository at a time.

**[git-trim](https://github.com/foriequal0/git-trim)** solves the same problem for one repository, with questions before it deletes. In December 2026, the differences are:

- git-pare checks a whole folder of repositories in one run. git-trim checks one.
- git-pare checks every local branch. git-trim is built around branches that have an upstream.
- git-pare only shows branches until you add `--delete`. git-trim asks first, and `--dry-run` only shows.
- git-pare has tab-separated output for scripts. git-trim is interactive.
- git-trim supports several base branches (git-flow) and fork workflows. git-pare uses one default branch and the remote `origin`.

Use git-trim for git-flow or a fork workflow. Use git-pare to clean up many repositories at once, or when the branches have no upstream.

## Speed

git-pare uses [gitoxide](https://github.com/GitoxideLabs/gitoxide) and checks repositories in parallel. A repository with new branches takes milliseconds. On one laptop, with old test branches, it took 1.1 seconds for the Home Assistant frontend (24,000 commits) and 3.6 seconds for Home Assistant core (126,000 commits). git-trim took 2.0 and 4.9 seconds. These numbers are local, so read them as a rough guide. [DEVELOPING.md](DEVELOPING.md#benchmark) has the table, the versions and the limits.

A commit-graph file makes git-pare faster in a large repository with old branches. A new clone has none. To write one:

```sh
git commit-graph write --reachable
```

To keep it up to date, run `git maintenance start` in the repository. If git-pare checks more than 5000 commits without a commit-graph, it prints this advice on stderr.

## How it is made

AI agents write most of the code. These checks keep the result safe:

- Integration tests that build scratch repositories with the git command.
- A benchmark on real open source repositories. It builds merged, rebased, squashed and open test branches and checks that git-pare finds the right ones. See [DEVELOPING.md](DEVELOPING.md).
- Read-only behaviour by default, protected branch names, and a printed commit for each deleted branch.

If git-pare shows or deletes a branch whose work is not on the default branch, that is a bug. Please open an issue with the commands that cause it.

## More

- [`USAGE.md`](USAGE.md): every option, output for scripts, clones, and the checks in detail
- [`CHANGELOG.md`](CHANGELOG.md): the changes in each release
- [`DEVELOPING.md`](DEVELOPING.md): the toolchain, the tests, the release and the benchmark
- [`CONTRIBUTING.md`](CONTRIBUTING.md): how to contribute

## Licence

MIT
