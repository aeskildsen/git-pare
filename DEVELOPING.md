# Developing git-pare

This document tells you how to build, test and release git-pare.

## Toolchain

git-pare needs Rust 1.95 or later (`rust-version` in `Cargo.toml`). The Nix dev shell (`flake.nix`) supplies all tools: Rust with clippy and rustfmt, git, `just`, actionlint, `gh`, hyperfine for the benchmark, and Tailor. Run each command in it, for example `nix develop -c just test`. With direnv and nix-direnv, run `direnv allow` once; the shell then loads when you go into the folder.

### Just recipes

The shared `just` recipes come from Tailor (`just/tailor.just`); `just/project/` has the commands of git-pare. Run `just --list` to see them all.

| Recipe | What it runs in git-pare |
|---|---|
| `just check` | The fast check: the tests (`just test`). The tests are fast, so there is no separate fast check |
| `just test` | `cargo test` |
| `just lint` | actionlint, `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings`. `just lint correct` runs `cargo fmt` first |
| `just build` | `cargo build --release` into `target/release/` |
| `just release <x.y.z>` | Makes the annotated tag `v<x.y.z>` (see [Release](#release)) |

`nix build` makes the Nix package into `result/bin/git-pare`.

## Release

git-pare uses [Semantic Versioning](https://semver.org/). `Cargo.toml` holds the version, and each release has a tag `v<version>`. There are no releases on crates.io and no prebuilt binaries.

1. In a pull request, set the new version in `Cargo.toml`, run `cargo check` to update `Cargo.lock`, and move the `Unreleased` items in `CHANGELOG.md` to a section for the new version.
2. Merge the pull request, then update the local `main`.
3. Run `nix develop -c just release <version>`. The recipe makes the tag only if `Cargo.toml`, `Cargo.lock` and `CHANGELOG.md` agree with the version.
4. Push the tag with `git push origin v<version>`.

## Benchmark

`bench/run.sh` measures the speed and the correctness of git-pare. It uses public repositories at fixed commits. `bench/repos.tsv` lists them: ripgrep, the Home Assistant frontend and core, SuperCollider and the Linux kernel (1.5 million commits).

In each repository, the script makes test branches from real commits. The commits are 10, 100, 1,000 and 10,000 commits below the tip. For each commit, the script makes four branches:

| Branch | Content | Correct result |
|---|---|---|
| `bench/dN-merged` | The commit | `merged` |
| `bench/dN-rebased` | The change of the commit, as a new commit | `rebased` |
| `bench/dN-squashed` | The change of the commit, in two commits | `squashed` |
| `bench/dN-open` | The change of the commit, with one more line | Not found |

The script measures each repository three times: with a split commit-graph, with a single-file commit-graph and without a commit-graph.

```sh
nix develop -c bench/run.sh                  # all repositories
nix develop -c bench/run.sh ripgrep          # one repository
PARE=path/to/other/git-pare BENCH_LABEL=other nix develop -c bench/run.sh
```

The first run downloads approximately 5 GB (the kernel is 3.6 GB of it) into `$XDG_CACHE_HOME/git-pare-bench`. Each run writes a TSV file into `results/` in that directory. The header of the script lists all settings.

### Check against git and git-trim

`bench/run.sh` takes the correct result from the way that it builds each branch. `bench/compare.sh` asks git as well. For about 200 commits in each repository, it makes the four branches above and a fifth branch, the change with a space at the end of each added line. It compares git-pare with `git merge-base --is-ancestor` and `git cherry`, and with the way that the branch was built. With `GIT_TRIM`, it also asks git-trim, which it runs with `--dry-run`.

```sh
GIT_TRIM="nix run nixpkgs#git-trim --" nix develop -c bench/compare.sh
```

A line that starts with `DANGER` is a branch that git-pare finds and git does not find: this can delete work that is not on the default branch. `MISS` is the other direction: git-pare does not show a branch that git finds. git cherry and git-trim ignore whitespace and git-pare does not, so the fifth branch is not a fault when git-pare does not find it.

`bench/golden.tsv` fixes the result for each case where the construction, git and git-trim agree. git-pare must give that result. The basis `strict` is a whitespace change that git-pare does not find, and `conservative` is a branch that git-pare does not show because the place of its change is not clear (the same lines occur twice in the file). `GOLDEN=write GIT_TRIM=... bench/compare.sh` writes the list again after a change that is correct.

## Demo recordings

`demo/basic.gif` and `demo/advanced.gif` in the README are recordings of the real program. [VHS](https://github.com/charmbracelet/vhs) makes them from `demo/basic.tape` and `demo/advanced.tape`. `demo/setup.sh` makes the repositories that the recordings use, in `/tmp/git-pare-demo`, with only git.

```sh
nix develop -c just demo
```

Run it again after a change to the output of git-pare, and commit the new GIFs. The commit dates are relative to the time of the run, so the ages are the same each time, but the ids of the deleted commits change, and so do the bytes of the GIFs. VHS needs ttyd and ffmpeg; the Nix dev shell has them.

