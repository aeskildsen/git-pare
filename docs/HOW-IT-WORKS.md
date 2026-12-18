# How git-pare works

This page says how git-pare decides that a branch is stale, and what it never deletes. The [README](../README.md) has the short version.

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
- The default branch, `main`, `master`, `trunk` and `develop`, local and on the remote. Use `--protect` and `--unprotect` to change this. See [Protected branches](USAGE.md#protected-branches).
- A branch that is checked out in a worktree, or that a rebase or a bisect works on. With `--switch`, git-pare can switch away from a clean worktree first.
- A branch on the remote that someone pushed to after your last fetch.

git-pare shows the last commit of each branch that it deletes, so you can restore it.

## What git-pare does not check

git-pare does not check whether a change is still there after later commits on the default branch. If a squash merge was reverted on the default branch, the branch is still stale: its change was on the default branch, and the revert is a later change like any other. The same is true if a later commit rewrote the change, for example in a translation. The branch is in the history of the default branch, and you can restore it from the commit that git-pare shows.
