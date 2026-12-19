# AGENTS.md

Guidance for coding agents in this repository. `docs/DEVELOPING.md` is the reference for the toolchain, the tests and the release. Read it first.

## Environment

- Run each command in the Nix dev shell: `nix develop -c <command>`. Do not rely on direnv; it loads only in interactive terminals.
- Use the `just` recipes: `just test` for the tests, `just lint` for rustfmt and clippy (warnings are errors). Run both before you hand off.

## Code

- git-pare reads git data with gitoxide (`gix`). It does not run the `git` command to find stale branches.
- git-pare must not delete a branch whose changes are not on the base branch. A change to the detection (merged, rebased, squashed) needs tests for a branch that git-pare must not find. When a result is not sure, git-pare does not show the branch.
- `docs/DEVELOPING.md` ("Checks") says which check to run for which change. Run `bench/compare.sh` after a change to the detection, and `bench/run.sh` (see "Benchmark" in `docs/DEVELOPING.md`) after a change that can make git-pare slower. It downloads approximately 5 GB the first time; `bench/run.sh ripgrep` runs one small repository.

## Releases

- A pull request that changes the behaviour of git-pare adds a line under `## [Unreleased]` in `CHANGELOG.md`.
- A release is a tag push. `just release <x.y.z>` makes the tag after its checks, and `git push origin v<x.y.z>` publishes it. Do both only when the user tells you to.
