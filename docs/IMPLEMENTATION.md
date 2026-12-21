# Branch detection and safeguards

This document outlines how git-pare detects stale git branches and how it protects key branches from deletion.

## Finding stale branches

A branch is _stale_ if the base branch already has all of its changes. The changes can reach the base branch by a merge, a rebase, a squash merge, or as part of a stack. git-pare finds this with the four checks below. It does not check whether the changes are still there after later commits on the base branch (see [Limitations](#limitations)).

git-pare compares commits and branches by something called a _change-hash_. Like git's [patch-id](https://git-scm.com/docs/git-patch-id), a change-hash identifies a set of changes by way of hashing a diff. But unlike git's patch-id, git-pare calculates change-hashes including the file mode, the exact lines with some lines of context, and whitespace (which is significant in languages like Python and YAML).

git-pare compares each branch with the _base branch_. This is the [default branch](USAGE.md#the-base-branch) of the repository, unless you choose another branch with `--base`.

git-pare does four checks, in sequence:

1. **merged**: A branch is considered merged when its last commit is contained within the base branch. This is the common scenario of a [normal or fast-forward merge](https://git-scm.com/docs/git-merge). A new branch without commits also gets this result, which git-pare notes with a "no commits of its own" message.
2. **rebased**: Each commit on the branch has a commit with the same change-hash on the base branch. A [cherry-pick](https://git-scm.com/docs/git-cherry-pick) or what GitHub calls [rebase and merge](https://docs.github.com/en/pull-requests/reference/pull-request-merges#rebase-and-merge-your-commits) gives this result. Since the change-hash includes whitespace and the file mode, a commit can have a different change-hash than its copy on the base branch, although git's patch-id finds the two equal, for example after a change of the indentation. git-pare then does not show the branch, because it cannot prove that the change is on the base branch.
3. **squashed**: The full change of the branch has the same change-hash as one commit on the base branch. A [squash merge](https://git-scm.com/docs/git-merge#Documentation/git-merge.txt---squash) gives this result.
4. **stacked**: The branch is the lower part of a [stack of pull requests](https://docs.github.com/en/pull-requests/get-started/about-stacked-prs), and the top of the stack has one of the results above. In a stack, each branch builds on the branch below it, so the last commit of the lower branch is an ancestor of the last commit of the upper branch.

When the top branch is squash-merged, its squash commit also holds the changes of all the branches below it. The lower branches are then stale, but the checks above do not find them, because their commits are not on the base branch. git-pare also makes sure that the upper branch still has the change of the lower branch: no later commit of the upper branch touches a line that the lower branch added, or the place where it removed lines. If a file is not a regular text file, it must be the same in both branches. If git-pare is not sure, it does not show the lower branch.

### Limitations

git-pare does not check whether a change is still there after later commits on the base branch. If a squash merge was reverted on the base branch, the branch is still stale: its change was on the base branch, and the revert is a later change like any other. The same is true if a later commit rewrote the change, for example in a translation. The branch is in the history of the base branch, and you can restore it from the commit that git-pare shows.

In some cases, what is usually understood as stale branches cannot be detected.

- Fixing a conflict in a squash commit renders different change-hashes and so cannot be detected as stale.
- If the lines around a change are the same at another place of the file, git-pare uses more context lines (up to 48). If the place is still not clear, the change has no change-hash, because it could be at the other place.

## Safeguards

The purpose of git-pare is to detect and remove stale branches. Since deletion is a destructive action, git-pare is designed to err on the side of caution. If the checks described above cannot prove that a branch's change is present, git-pare thus does not show or delete the branch. Because of this, git-pare can in certain scenarios miss a branch that in practice would be considered stale (see [Limitations](#limitations)). The tests have a case for each of the known ways that this can happen, for example with a different indentation, a different file mode, or a later commit that replaced a change.

### Special protections

By default, the following branch scenarios are protected from detection and removal by git-pare:

- The repo's configured default branch.
- `main`, `master`, `trunk` and `develop`, local and on the remote. See [the usage documentation](USAGE.md#protected-branches) on how to override this or protect other branches by name.
- A branch that is checked out in a worktree, or that a rebase or a bisect works on.
- A branch on the remote that someone pushed to after your last fetch.

As an extra precaution for cases where the user regrets deleting a branch, git-pare shows the last commit of each deleted branch, so it can be [restored](https://www.baeldung.com/ops/git-recover-deleted-branch).

