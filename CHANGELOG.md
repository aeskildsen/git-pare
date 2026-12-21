# Changelog

All important changes to git-pare are in this file. The first releases had the name trim. The format is from [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). git-pare uses [Semantic Versioning](https://semver.org/). Before version 1.0, a change to the minor version (0.1 to 0.2) can change the options or the results. A change to the patch version (0.1.0 to 0.1.1) only fixes problems.

## [Unreleased]

## [0.6.1] - 2026-12-21

A release of the documentation only. The program is the same as in 0.6.0.

### Fixed

- `docs/IMPLEMENTATION.md` now completes the text of the `rebased` check: a change of whitespace or of the file mode gives a different change-hash, so git-pare does not show such a branch.
- `docs/USAGE.md` now lists `--man` with the other options.
- The benchmark numbers for ripgrep and the Home Assistant frontend come from a new run.

## [0.6.0] - 2026-12-21

### Changed

- git-pare checks the base commits of one repository on all processor cores. In the benchmark suite, it was up to 3 times faster. On a medium history it uses up to 30% more memory.

## [0.5.0] - 2026-12-19

### Added

- The archives on the releases page contain the manual page as `git-pare.1`.
- The manual page tells what a stale branch is, which base branch git-pare uses and which branches it never deletes.

### Changed

- **Breaking:** `--remotes` is now `--remote <NAME>`, and it takes the name of the remote. Before, git-pare used only `origin`. `-r` still works but needs a name: `-r origin`.
- `--base-remote <NAME>` sets the remote that gives the base branch (`origin` by default), so a fork can use `upstream`. `--fetch` fetches this remote, and the remote of `--remote`.
- The help text and the documentation say "base branch" for the branch that git-pare compares with, and define what a stale branch is.

## [0.4.1] - 2026-12-19

### Changed

- The commit id that git-pare prints for a deleted branch has the length that git uses, as in `git log --oneline`: 7 characters in a small repository, and more in a large one or with `core.abbrev`. It was always 10 characters.
- Reorganised documentation throughout the repo, with a more focused readme and documentation of core implementation decisions and usage details on docs/.

## [0.4.0] - 2026-12-17

The release with the new name, `git-pare`.

### Added

- Prebuilt binaries on GitHub Releases for Linux, macOS (x86_64 and aarch64) and Windows (x86_64), with an installer script for Linux and macOS and one for Windows.
- The `stacked` result: a branch whose last commit is an ancestor of a rebased or squashed branch. Before, git-pare did not find the lower branches of a stack when only the top branch was squash-merged.
- A hint on stderr when git-pare checks more than 5000 commits in a repository without a commit-graph. The README tells how to write a commit-graph.
- `--man` writes the manual page, so that `git pare --help` works. The Nix package installs the page.
- `--protect` adds branch names that git-pare never deletes (with `*` and `?`). `--unprotect` allows git-pare to delete a name that it protects without this option.

### Changed

- With `--delete` in a pipe, git-pare now writes tab-separated lines: `deleted`, repository, branch, result, commit to restore the branch and a note. A switch is `switched`, repository and branch. Before, the lines were free text (`Deleted <branch> in <path> (...)`).
- git-pare says "no commits of its own" for a branch whose tip is the tip of the base, in the list and when it deletes the branch (also after `--switch`), and with `no-commits` in the pipe output.
- The program has a new name: `git-pare`. Git runs it as the subcommand `git pare`. The earlier name `trim` is taken on crates.io by another project. The environment variable of `bench/run.sh` is now `PARE`.
- git-pare never deletes the default branch, `main`, `master`, `trunk` and `develop`, and does not show them. Before, `--base develop --delete` deleted `main`, and `--delete` deleted `develop` after a release, also on the remote with `--remotes`.

### Fixed

- `--fetch` followed the setting `fetch.prune` of the user, so it could remove remote-tracking branches, although the README said that it does not prune. It now never prunes and never fetches submodules.
- git-pare now says on stderr when a path has no git repository, for example a bare repository, and does not only show "No stale branches".
- git-pare scanned a repository twice when a linked worktree was in the same folder, or when a path was given twice. The two scans deleted the same branches at the same time and one of them failed. git-pare now scans each repository once and prefers the main worktree.
- The same change in another place of a file with repeated lines (for example runs of `}`) had the same patch-id, so git-pare could show a branch whose change was in a different place on the default branch. git-pare now uses more context lines (up to 48) for a change in a place that the file repeats. If the place is still not clear, the change has no patch-id, and git-pare does not show the branch.
- `--remotes --delete` deleted a branch on the remote when only the local default branch contained it, for example after a merge that was not pushed. The remote branch could be the only published copy of the work. A branch on the remote is now compared with `origin/<default>` only.
- A delete that failed in a repository (for example because of a lock file) hid the branches that git-pare had already deleted, with their restore commits, and stopped the other deletes. git-pare now reports each deleted branch, shows the error for the failed one, and goes on.
- git-pare deleted a local branch that got a new commit after the check. The delete now needs the commit that the check found.
- git-pare deleted a branch while a rebase or a bisect worked on it, because HEAD is a commit then. git-pare now keeps such a branch, also in a linked worktree.
- In a partial clone, the error said only that an object was missing. It now says that the repository is a partial clone.
- A change of the indentation was equal to a change of the same line with different whitespace. git-pare now compares the exact lines, so it does not show a branch whose indentation differs from the default branch.
- A change of the executable bit was equal to a change of the executable bit in the other direction. The file mode is now part of the patch-id.
- A lower branch of a stack was shown when a later commit of the upper branch replaced or edited its lines in the same file. git-pare now compares the lines, not only the file names.

## [0.3.0] - 2026-12-11

### Added

- `--fetch` runs `git fetch origin` in each repository before the check. trim then finds a branch that was merged on the forge after the last fetch, also when the local default branch is behind.
- `just check` again. It runs `just test`, because the tests are fast.

### Changed

- The README is for users. The toolchain, the `just` recipes, the release and the benchmark are in `docs/DEVELOPING.md`.

## [0.2.0] - 2026-11-28

### Added

- `--switch` with `--delete`: if the branch of the worktree is stale, trim switches to the base branch and then deletes the stale branch. trim does not switch a worktree with changes that are not committed, or with a merge, rebase or other operation in progress.

### Changed

- Wording about contributing - AI contributions don't need attribution.

### Removed

- The `just check` recipe. The tests are fast, so just use `just test`.

## [0.1.0] - 2026-11-28

The first release.

### Added

- Find local branches whose changes are already on the default branch: after a merge, a rebase or a squash merge.
- `--delete` deletes these branches. trim does not delete a branch that is checked out in a worktree.
- `--remotes` also checks the branches of `origin`. With `--delete`, trim deletes them on the remote with a lease.
- `--base` sets the branch to compare with. `--depth` sets how deep trim searches a directory for repositories.
- Output in groups by repository on a terminal, and one branch on each line in a pipe. `--color` and `NO_COLOR` control the colour.
