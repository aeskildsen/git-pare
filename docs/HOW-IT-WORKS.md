# Core functionality in git-pare

This document outlines how git-pare detects stale git branches and how it protects key branches from deletion.

## A key difference: _patch-id_ vs _change-hash_

To find similarities between commits and branches, git-pare uses a mechanism called a _change-hash_. Like git's [patch-id](https://git-scm.com/docs/git-patch-id), a change-hash identifies a set of changes by way of hashing. But unlike git's patch-id, git-pare calculates its own change-hashes by including the file mode, the exact lines with some lines of context, and whitespace (which is significant in languages like Python and YAML). It does not include line numbers.

## Finding stale branches

git-pare does four checks in sequence:

1. **merged**: A branch is considered merged when the default branch contains its last commit.
2. **rebased**: Each commit on the branch has a commit with the same change-hash on the default branch. A rebase merge or a [cherry-pick](https://git-scm.com/docs/git-cherry-pick) gives this result.
3. **squashed**: The full change of the branch has the same change-hash as one commit on the default branch. A [squash merge](https://git-scm.com/docs/git-merge#Documentation/git-merge.txt---squash) gives this result.
4. **stacked**: The branch is a lower part of a branch with one of the results above: its last commit is an ancestor of the last commit of that branch. A stack of pull requests gives this result when only the top one is squash-merged. git-pare also makes sure that the upper branch still has the change of the lower branch: no later commit of the upper branch touches a line that the lower branch added or the place where it removed lines. If a file is not a regular text file, it must be the same in both branches. If git-pare is not sure, it does not show the lower branch.

A change-hash is a hash of a change. It includes the file mode and the exact lines, also whitespace, because the indentation has a meaning in some files. It does not include line numbers. Thus, a change keeps its change-hash when it moves to a different parent commit.

### Limitations: Stale branches that are not detected

git-pare can miss a stale branch. For example, if a person fixed a conflict in the squash commit, the change-hashes are different. If the lines around a change are the same at another place of the file, git-pare uses more context lines (up to 48). If the place is still not clear, the change has no change-hash, because it could be at the other place. git-pare does not show a branch that has a change that is not on the default branch.

A new branch without commits also gets this result, and git-pare says "no commits of its own" for it, also when `--delete --switch` switches away from it and deletes it.


## Safeguards

- A branch whose changes are not on the default branch. The checks prove that a change is there. If they cannot prove it, git-pare does not show the branch. Because of this, git-pare can miss a stale branch (for example, after a conflict fix in the squash commit), but it must not show a branch with work that is not on the default branch. The tests have a case for each way that this can fail, for example a different indentation, a different file mode, and a later commit that replaced a change.
- The default branch, `main`, `master`, `trunk` and `develop`, local and on the remote. Use `--protect` and `--unprotect` to change this. See [Protected branches](USAGE.md#protected-branches).
- A branch that is checked out in a worktree, or that a rebase or a bisect works on. With `--switch`, git-pare can switch away from a clean worktree first.
- A branch on the remote that someone pushed to after your last fetch.

git-pare shows the last commit of each branch that it deletes, so you can restore it.

## What git-pare does not check

git-pare does not check whether a change is still there after later commits on the default branch. If a squash merge was reverted on the default branch, the branch is still stale: its change was on the default branch, and the revert is a later change like any other. The same is true if a later commit rewrote the change, for example in a translation. The branch is in the history of the default branch, and you can restore it from the commit that git-pare shows.
