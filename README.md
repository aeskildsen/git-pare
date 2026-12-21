# git-pare

git-pare cleans up [stale branches](docs/IMPLEMENTATION.md#finding-stale-branches) in all your git repositories at once, including the squash-merged and rebased ones that `git branch --merged` misses.

![git-pare lists the stale branches of a repository and deletes them](docs/demo/basic.gif)

- **Handles multiple repositories in one go.** Point it at a folder such as `~/src`. It finds the repositories below it.
- **Finds more than `git branch --merged`.** It finds merged, rebased and squash-merged branches, and the lower branches of a stack of pull requests. The branches need no upstream.
- **Works fast.** Small repositories take milliseconds, and it was faster than git-trim in every repository we benchmarked. See [Performance](#performance).
- **Safe by default.** It shows branches and changes nothing until you add `--delete`. It never deletes a branch whose changes are not on its base branch (the [default branch](docs/USAGE.md#the-base-branch), unless you use `--base`). It prints the last commit of each deleted branch, so you can restore it. [IMPLEMENTATION.md](docs/IMPLEMENTATION.md) says how it decides, and what it never deletes.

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

`git pare --help` needs the manual page. The Nix package installs it, and each archive on the releases page has it as `git-pare.1`. After another install, run `git pare --man | install -D /dev/stdin ~/.local/share/man/man1/git-pare.1`. Without the page, use `git pare -h` or `git-pare --help`.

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
  deleted  redesign  squashed  was 3f9c2a1

Deleted 1 branch.
```

A path is a repository or a folder. git-pare looks two folder levels down for repositories. Without a path, it uses the current folder.

git-pare reads only your local copy of the remote. Add `--fetch` to get the newest state first.

| Option | What it does |
|---|---|
| `-d`, `--delete` | Delete the stale branches. |
| `-s`, `--switch` | With `--delete`: if the checked-out branch is stale, switch to the base branch first. |
| `-f`, `--fetch` | Run `git fetch` first, for the base remote. |
| `-r`, `--remote <NAME>` | Also check the branches on this remote. With `--delete`, delete them there. |
| `--base-remote <NAME>` | The remote that gives the base branch (`origin` by default). Use it in a fork. |
| `-b`, `--base <BRANCH>` | Use this branch as the base branch, not the default branch. |
| `--protect`, `--unprotect` | Add names to the list of branches that are never deleted, or take names out. |
| `--depth <N>` | How many folder levels to search. The default is 2. |
| `--color <WHEN>` | `auto`, `always` or `never`. |

To restore a deleted branch, use the commit that git-pare printed:

```sh
git branch <name> <commit>
```

[USAGE.md](docs/USAGE.md) has the details: every option, the output for scripts, and shallow and partial clones.

## Comparison with other tools

**[`git branch --merged`](https://git-scm.com/docs/git-branch#Documentation/git-branch.txt---mergedcommit)** finds only branches whose commits are also on the base branch. When a Git forge such as GitHub or GitLab squash-merges or rebase-merges a pull request, those merged branches will not be found by `git branch --merged`. It checks one repository at a time.

**[git-trim](https://github.com/foriequal0/git-trim)** solves the same problem as git-pare, but for one repository per invocation, with questions before it deletes. In December 2026, the differences between git-pare and git-trim are:

- git-pare checks a whole folder of repositories in one run. git-trim checks one.
- git-pare checks every local branch. git-trim is built around branches that have an upstream.
- git-pare only shows branches until you add `--delete`. git-trim asks first, and `--dry-run` only shows.
- git-pare has tab-separated output for scripts. git-trim is interactive.
- git-trim supports several base branches (git-flow) and fork workflows. git-pare uses one base branch. In a fork, `--base-remote upstream` takes it from the project, see [Forks](docs/USAGE.md#forks).
- git-pare and git-trim both perform quite efficiently. See [Performance](#performance) for a comparison.

You may wish to use git-trim for git-flow or a fork workflow. git-pare is particularly useful in cleaning up many repositories at once, or when the branches have no upstream.

## Performance

git-pare uses [gitoxide](https://github.com/GitoxideLabs/gitoxide). It checks repositories in parallel, and it also checks the commits of one repository on all processor cores. In most everyday situations, runtime for git-pare on a repository with recent branches will be in the milliseconds range.

In a test on one laptop, with years old branches created for the purpose of testing, git-pare's stale branch detection took 0.68 seconds for the Home Assistant frontend (24,000 commits) and 1.2 seconds for Home Assistant core (126,000 commits). git-trim took 2.0 and 4.9 seconds. These numbers are local and not thoroughly tested on different hardware, so read them as a rough guide. git-pare uses all processor cores, so its times change with the number of cores. See the benchmark documentation in [DEVELOPING.md](docs/DEVELOPING.md#benchmark) for further details.

### Performance optimisation with git's commit-graph

A [commit-graph](https://git-scm.com/docs/git-commit-graph) improves the performance of git-pare. This mostly matters in large repositories with old branches.

A freshly cloned repo usually doesn't have a commit-graph. To write one:

```sh
git commit-graph write --reachable
```

To keep a commit-graph up to date, run `git maintenance start` in the repository. If git-pare checks more than 5000 commits in a repo without a commit-graph, it prints this advice on stderr.

## LLM usage in the development of git-pare

git-pare has been developed with the assistance of large language models. To ensure that git-pare works reliably and does what it says, these checks have been implemented:

- Integration tests that build scratch repositories with git and ensure git-pare only finds the branches that are [actually stale](docs/IMPLEMENTATION.md#finding-stale-branches).
- A benchmark on real open source repositories. It builds merged, rebased, squashed and open test branches and checks that git-pare finds the right ones. See [DEVELOPING.md](docs/DEVELOPING.md).
- git-pare's behaviour is read-only by default, common branch names are protected by default, and commit hashes are printed for each deleted branch.

If git-pare shows or deletes a branch whose work is not on the base branch, that is a bug. Please open an issue with the commands that cause it.

## Documentation

Beyond this document, git-pare is documented by the following sources:

- [`USAGE.md`](docs/USAGE.md): every CLI option, output for scripts, and clones
- [`IMPLEMENTATION.md`](docs/IMPLEMENTATION.md): how git-pare finds a stale branch and which safeguards are put into place to avoid unattended deletes
- [`CHANGELOG.md`](CHANGELOG.md): the changes in each release
- [`DEVELOPING.md`](docs/DEVELOPING.md): toolchain, tests, release procedure, and benchmarks
- [`CONTRIBUTING.md`](CONTRIBUTING.md): how to contribute to this project

## Licence

MIT
