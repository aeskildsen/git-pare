# Developing git-pare

This document tells you how to build, test and release git-pare.

## Toolchain

git-pare needs Rust 1.95 or later (`rust-version` in `Cargo.toml`). The Nix dev shell (`flake.nix`) supplies all tools: Rust with clippy and rustfmt, git, `just`, actionlint, `gh`, hyperfine for the benchmark, perf for profiles (Linux only), and Tailor. Run each command in it, for example `nix develop -c just test`. With direnv and nix-direnv, run `direnv allow` once; the shell then loads when you go into the folder.

### Just recipes

The shared `just` recipes come from Tailor (`just/tailor.just`); `just/project/` has the commands of git-pare. Run `just --list` to see them all.

| Recipe | What it runs in git-pare |
|---|---|
| `just check` | The fast check: the tests (`just test`). The tests are fast, so there is no separate fast check |
| `just test` | `cargo test` |
| `just lint` | actionlint, `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings`. `just lint correct` runs `cargo fmt` first |
| `just build` | `cargo build --release` into `target/release/` |
| `just profile <repo>` | Shows the functions where git-pare uses its time on one repository (see [Profile](#profile)) |
| `just man` | Writes the manual page `man/git-pare.1` from the options in `src/main.rs`. A test fails if the file is out of date |
| `just release <x.y.z>` | Makes the annotated tag `v<x.y.z>` (see [Release](#release)) |

`nix build` makes the Nix package into `result/bin/git-pare`.

## Checks

git-pare has three checks. Each one answers a different question.

| Check | Question | Input | Run it |
|---|---|---|---|
| `just test` | Does git-pare do the right thing in each case that we thought of? | Small repositories that the tests make with git | After each change |
| `bench/compare.sh` | Does git-pare agree with git on real history, and did an answer change since the last check? | About 200 real commits in each benchmark repository | After a change to the detection |
| `bench/run.sh` | How fast is git-pare, and does it find the 16 branches that the script built on purpose? | The same repositories, with and without a commit-graph | After a change that can make git-pare slower |

- The tests are the only check that covers edge cases that nobody found in a real repository (for example, two merge bases or a binary file). Add a test for each case that git-pare must not find.
- `bench/compare.sh` does not measure time. It asks git for the correct answer, so it does not depend on the way that the script builds a branch. The golden list in `bench/golden.tsv` keeps the answers of the last check. A change in an answer shows as `GOLDEN`.
- `bench/run.sh` measures time and memory. Its correctness check is small. It cannot replace the other two checks.

A change to the detection passes when all tests pass, `bench/compare.sh` shows no `DANGER`, `MISS`, `BUILD` or `GOLDEN`, and `bench/run.sh` shows that all branches are correct. A change that only makes git-pare faster must also pass all three: the answers must stay the same.

## Release

git-pare uses [Semantic Versioning](https://semver.org/). `Cargo.toml` holds the version, and each release has a tag `v<version>`. A tag push also starts the workflow `.github/workflows/release.yml`. [dist](https://github.com/axodotdev/cargo-dist) writes it from `dist-workspace.toml`, builds the binaries for five systems, and puts them with two installer scripts on GitHub Releases. Do not edit the workflow by hand. After a change to `dist-workspace.toml`, run `dist generate` (`nix run nixpkgs#cargo-dist -- generate`) and commit the result. The version of dist must be the `cargo-dist-version` in `dist-workspace.toml`: check it with `nix run nixpkgs#cargo-dist -- --version`, because a different version writes a different workflow. A pull request runs only `dist plan`. `cargo publish` for crates.io is a separate step of the user.

1. In a pull request, set the new version in `Cargo.toml`, run `cargo check` to update `Cargo.lock`, run `just man` (the page shows the version), and move the `Unreleased` items in `CHANGELOG.md` to a section for the new version.
2. Merge the pull request, then update the local `main`.
3. Run `nix develop -c just release <version>`. The recipe makes the tag only if `Cargo.toml`, `Cargo.lock`, `CHANGELOG.md` and `man/git-pare.1` agree with the version.
4. Push the tag with `git push origin v<version>`.

## Benchmark

`bench/run.sh` measures the speed of git-pare, and checks that it finds the branches that the script built. It uses public repositories at fixed commits. `bench/repos.tsv` lists them: ripgrep, the Home Assistant frontend and core, SuperCollider and the Linux kernel (1.5 million commits).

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

### Results

The table shows the mean time of three runs after one warm-up run, and the peak memory in MiB. "Commit-graph" is a single-file commit-graph. All 16 test branches of each repository were correct in each git-pare run (12 of 12 in ripgrep).

| Repository | Commits | git-pare, commit-graph | git-pare, none | git-trim, commit-graph | git-trim, none |
|---|---|---|---|---|---|
| ripgrep | 2,381 | 0.022 s (15) | 0.033 s (15) | 0.12 s (15) | 0.14 s (15) |
| Home Assistant frontend | 23,677 | 0.52 s (258) | 0.60 s (257) | 1.97 s (125) | 2.25 s (137) |
| SuperCollider | 27,221 | 0.45 s (204) | 0.61 s (216) | 2.54 s (175) | 2.99 s (188) |
| Home Assistant core | 126,170 | 1.21 s (334) | 1.28 s (343) | 4.85 s (292) | 5.66 s (302) |
| Linux kernel | 1,510,628 | 85 s (3,751) | 211 s (3,745) | 18 min (3,447) | 19 min (5,033) |

How to read it:

- The git-pare numbers are from 2026-12-21 (ripgrep and the Home Assistant frontend) and 2026-12-20 (the others), the git-trim numbers from 2026-12-17. git-trim is 0.4.4. The other tools are git 2.56.0 and hyperfine 2.0.0. The machine is one Linux laptop with 12 threads and 16 GB of memory. We did not repeat the measurements on other machines. git-pare uses all processor threads, so its times change with the number of threads.
- The tools do different work. git-pare finds merged, rebased, squashed and stacked branches by change-hash. git-trim has its own methods, and it runs here with `--no-update --dry-run --delete local`. So the table compares two tools on one task, not two implementations of the same algorithm.
- The test branches are made by `bench/run.sh`. A real repository has other branches, and its files can be out of the operating-system file cache. The benchmark runs one warm-up run, so the table does not show that case.
- Each commit of a test branch has a date one second after its parent, as in a real repository. The dates matter without a commit-graph: git searches the history by commit date, and a branch commit that is older than the history under it makes the search slower. The same dates apply to both tools.
- The kernel is a stress test. Each tool needs several GB of memory there.

### Check against git and git-trim

`bench/run.sh` takes the correct result from the way that it builds each branch. `bench/compare.sh` is a check of the correctness only: it does not measure time. It asks git as well. For about 200 commits in each repository, it makes the four branches above and a fifth branch, the change with a space at the end of each added line. It compares git-pare with `git merge-base --is-ancestor` and `git cherry`, and with the way that the branch was built. With `GIT_TRIM`, it also asks git-trim, which it runs with `--dry-run`.

```sh
GIT_TRIM="nix run nixpkgs#git-trim --" nix develop -c bench/compare.sh
```

A line that starts with `DANGER` is a branch that git-pare finds and git does not find: this can delete work that is not on the base branch. `MISS` is the other direction: git-pare does not show a branch that git finds. git cherry and git-trim ignore whitespace and git-pare does not, so the fifth branch is not a fault when git-pare does not find it.

`bench/golden.tsv` fixes the result for each case where the construction, git and git-trim agree. git-pare must give that result. The basis `strict` is a whitespace change that git-pare does not find, and `conservative` is a branch that git-pare does not show because the place of its change is not clear (the same lines occur twice in the file). `GOLDEN=write GIT_TRIM=... bench/compare.sh` writes the list again after a change that is correct. It replaces the whole list, so it takes no repository names. It writes nothing after a `DANGER` or `TRIM` case. A new `conservative` or `coincidence` case shows as `NEW EXCEPTION`; read each one, then run again with `GOLDEN_ACCEPT_NEW=1`.

### Profile

`just profile <repo> [options]` makes a release build, runs it on the repository with `perf record`, and shows each function that used 0.5 percent of the time or more. It works only on Linux.

```sh
nix develop -c just profile ~/.cache/git-pare-bench/ha-core
```

The profile is flat: it shows the time in each function, but not the function that called it. This makes it work with `kernel.perf_event_paranoid = 2`, the default on many Linux systems. It uses the software event `cpu-clock`, because the hardware counters do not record on some processors with two types of cores. Call stacks (`perf record --call-graph dwarf`) need a lower `perf_event_paranoid` value.

## Demo recordings

`docs/demo/basic.gif` in the README is a recording of the real program. [VHS](https://github.com/charmbracelet/vhs) makes it from `docs/demo/basic.tape`. `docs/demo/setup.sh` makes the repository that the recording uses, in `/tmp/git-pare-demo`, with only git.

```sh
nix develop -c just demo
```

Run it again after a change to the output of git-pare, and commit the new GIF. The commit dates are relative to the time of the run, so the ages are the same each time, but the ids of the deleted commits change, and so do the bytes of the GIF. VHS needs ttyd and ffmpeg; the Nix dev shell has them.

