# Using git-pare

This page has the details that the [README](../README.md) leaves out: every option, how git-pare chooses the base branch, the output for scripts, and the special cases. [IMPLEMENTATION.md](IMPLEMENTATION.md) says how git-pare decides that a branch is stale and what it never deletes.

## Options

| Option | Function |
|---|---|
| `-d`, `--delete` | Delete the branches that git-pare finds. git-pare does not delete a branch that is checked out in a worktree. |
| `-s`, `--switch` | With `--delete`: if the branch of the worktree at the path is stale, switch to the base branch first, then delete the stale branch. See [Switch away from a stale branch](#switch-away-from-a-stale-branch). |
| `-f`, `--fetch` | Run `git fetch` for the base remote in each repository before the check, and for the remote of `--remote`. See [Fetch first](#fetch-first). |
| `-r`, `--remote <NAME>` | Also check the branches of the remote `<NAME>`. With `--delete`, delete them on the remote. See [Delete on the remote](#delete-on-the-remote). |
| `--base-remote <NAME>` | The remote that gives the base branch, `origin` by default. See [The base branch](#the-base-branch). |
| `-b`, `--base <BRANCH>` | Use this branch as the base branch, not the default branch. See [The base branch](#the-base-branch). |
| `--protect <NAMES>` | Never delete the branches that match these names. See [Protected branches](#protected-branches). |
| `--unprotect <NAMES>` | Allow git-pare to delete branches that it protects without this option. See [Protected branches](#protected-branches). |
| `--depth <N>` | Search for repositories to this number of directory levels. The default is 2. |
| `--color <WHEN>` | `auto`, `always` or `never`. The default is `auto`. |
| `--man` | Write the manual page in roff format to stdout, and do nothing else. See [Install](../README.md#install) for where to put it, so that `git pare --help` opens it. |

## The base branch

git-pare compares each branch with the base branch. Without `--base`, the base branch is the [default branch](https://git-scm.com/docs/git-remote#Documentation/git-remote.txt-set-head) of the repository: the branch that `<base remote>/HEAD` points to. The base remote is `origin`, unless you use `--base-remote`. If that `HEAD` does not exist, git-pare uses the first of `main`, `master` and `trunk` that exists. If none of them exists, use `--base`.

The base branch has two parts: the local branch, and `<base remote>/<base>`, for example `origin/main`. A branch is [stale](IMPLEMENTATION.md#finding-stale-branches) if one of them contains its changes. After a merge on the forge, the local branch is frequently behind the remote.

## Protected branches

git-pare never deletes, and does not show, these branches: the default branch, and the branches `main`, `master`, `trunk` and `develop`. This is also true for the same branch on the remote with `--remote`. A branch that is merged into another branch often is a long-lived branch, for example `develop` after a release, or `main` when you compare with `--base develop`. The branch of `--base` is never shown.

`--protect` adds names. A name can have `*` for any characters (also `/`) and `?` for one character. Separate names with a comma: `--protect 'release/*,hotfix-?'`.

`--unprotect` takes names out of the list above, if you do want git-pare to delete them: `--unprotect develop`. A name from `--protect` stays protected, also if `--unprotect` has it.

git-pare also keeps a branch that a rebase or a bisect works on, in the repository or in a linked worktree, as it keeps a checked-out branch. During a rebase, HEAD is a commit and not the branch.

## Shallow and partial clones

In a shallow clone, the history is cut. A branch whose commits are all inside the history that git has is checked as usual. For a branch that reaches past the cut, git-pare cannot show that its change is on the base branch, so it does not show the branch. In a partial clone (`git clone --filter=...`), git-pare needs file contents that git did not download to check a rebased or squashed branch. When it needs them, it stops with an error for the repository and deletes nothing. A branch that is plainly merged, with its tip in the history of the base branch, needs no file contents and is shown as usual. `git fetch --refetch` or a full clone solves the error.

## Output

On a terminal, git-pare shows the branches in groups by repository. Each group has a heading with the name and the path of the repository. A line at the end gives the totals. With `--delete`, a group also shows each checked-out branch that git-pare did not delete. If `--switch` can delete such a branch, the line at the end tells you.

In a pipe, git-pare writes one branch on each line, with a tab between the fields. The fields are the repository, the branch, the result and the age of the last commit. With `--delete`, git-pare writes one line for each deleted branch with these fields: `deleted`, the repository, the branch, the result, the abbreviated commit to restore the branch (its length follows `core.abbrev`, as in git), and the word `no-commits` if the branch had no commits of its own (otherwise the field is empty). A switch made by `--switch` is a line with `switched`, the repository and the branch that it switched to. A checked-out branch that git-pare did not delete gets a message on stderr. Use the pipe format in scripts.

On a terminal, git-pare uses colour. `--color never` or the `NO_COLOR` environment variable turns the colour off. `--color always` uses colour and the terminal layout also in a pipe, for example `git pare --color always | less -R`.

Errors go to stderr. The exit status is 0 if all checks and deletions are successful. It is 1 if an error occurs, and 2 if a path is not a directory.

## Fetch first

A pull request can merge on the forge while a feature branch is still checked out and the local base branch is behind. git-pare then cannot see the merge until `<base remote>/<base>` has the new commits. With `--fetch`, git-pare runs `git fetch` for the base remote in each repository before the check, and for the remote of `--remote` if that is a different remote. Your SSH and credential configuration apply, and git-pare needs the `git` command.

The fetch changes only the remote-tracking refs. It does not move or pull a local branch, and it does not prune. git-pare skips the fetch of a remote that the repository does not have. If a fetch fails (for example, no network), git-pare shows the error, checks with the refs from the last fetch, and exits with status 1. git-pare does not ask for a password.

`--fetch --delete --switch` handles the case in one command: git-pare fetches, sees that the checked-out branch is merged, switches to the local base branch and deletes the branch. The local base branch stays behind `<base remote>/<base>`. Run `git pull` after this.

## Delete on the remote

`--remote <NAME> --delete` deletes the branches on the remote `<NAME>` with `git push`. git-pare checks them against the base remote, so the two can be different remotes. git-pare only reads from the base remote and never deletes there. `--remote` needs a name, and git-pare stops with an error for a repository that does not have that remote. Your SSH and credential configuration apply. For this function and for `--switch`, git-pare needs the `git` command.

Each deletion has a lease on the commit that git-pare checked. If a person pushed to the branch after your last fetch, the remote does not delete the branch. git-pare then shows an error.

## Forks

In a fork, the remote `origin` is your copy and the project is another remote, for example `upstream`. A pull request merges on the project, so the base branch must come from there: `git pare --base-remote upstream --fetch`. To clean up your copy as well, add `--remote origin`. git-pare then compares the branches of the fork with `upstream/<base>` and, with `--delete`, deletes them on `origin` only.

## Switch away from a stale branch

Without `--switch`, git-pare does not delete a stale branch that is checked out. With `--delete --switch`, git-pare does `git switch` to the base branch in the worktree at the path, and then deletes the stale branch. git-pare does not pull the base branch.

git-pare does not switch, and keeps the branch, in these conditions:

- The worktree has changes that are not committed, staged or not staged. `git switch` would move them to the base branch. Untracked files do not stop the switch, because `git switch` stops by itself if a file would be overwritten.
- A merge, rebase, cherry-pick, revert, bisect or `git am` is in progress.
- The base branch is not a local branch.
- `git switch` fails, for example because the base branch is checked out in a different worktree.

The output tells the reason. git-pare does not switch a linked worktree of the repository at the path. A stale branch that is checked out in a linked worktree stays.

## Restore a branch

For each deleted branch, git-pare shows the last commit. To restore the branch, use this command:

```sh
git branch <name> <commit>
```
