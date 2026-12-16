#!/usr/bin/env bash
# Shared by run.sh and compare.sh: the clones of the public repositories and
# the test branches that are made from real commits. Source this file; it does
# not run anything. The caller sets $cache and, for make_branches, $repo and $idx.

# The branches that the scripts make are under refs/heads/$branch_prefix/.
branch_prefix=${branch_prefix:-bench}

# Fixed identities and dates give the same commit ids on each run.
export GIT_AUTHOR_NAME="git-pare bench" GIT_AUTHOR_EMAIL="bench@example.invalid"
export GIT_COMMITTER_NAME="git-pare bench" GIT_COMMITTER_EMAIL="bench@example.invalid"
export GIT_AUTHOR_DATE="2000-01-01T00:00:00Z" GIT_COMMITTER_DATE="2000-01-01T00:00:00Z"

repo=""
idx=""
# Automatic gc or maintenance would change the commit-graph during a run.
g() { git -C "$repo" -c gc.auto=0 -c maintenance.auto=false -c core.quotePath=false "$@"; }
gi() { GIT_INDEX_FILE=$idx git -C "$repo" "$@"; }

prepare_clone() {
  local name=$1 url=$2 branch=$3 pin=$4
  repo=$cache/$name
  if [[ ! -d $repo/.git ]]; then
    echo "== $name: cloning $url"
    git clone --quiet --no-checkout --single-branch --branch "$branch" "$url" "$repo"
  fi
  if ! g cat-file -e "$pin^{commit}" 2>/dev/null; then
    g fetch --quiet origin "$branch"
  fi
  g update-ref "refs/heads/$branch" "$pin"
  g update-ref "refs/remotes/origin/$branch" "$pin"
  g symbolic-ref HEAD "refs/heads/$branch"
  # A --single-branch clone has no origin/HEAD; a normal clone has one, and
  # git-pare uses it to find the default branch.
  g symbolic-ref "refs/remotes/origin/HEAD" "refs/remotes/origin/$branch"
  # Both scripts share the clones, so each one removes the branches of the other.
  g for-each-ref --format='delete %(refname)' refs/heads/bench/ refs/heads/cmp/ | g update-ref --stdin
}

# A commit about $1 commits below the tip, on the first-parent line. It must
# add or change at least two files and no others, and its first file must be
# text, so that the squashed and open branches can be made from it.
pick_commit() {
  local depth=$1 pin=$2 x
  while read -r x; do
    local status
    status=$(g diff-tree --no-commit-id -r --name-status "$x")
    (($(wc -l <<<"$status") >= 2)) || continue
    grep -qv $'^[AM]\t' <<<"$status" && continue
    local first
    first=$(head -n1 <<<"$status" | cut -f2-)
    [[ $(g diff-tree --no-commit-id -r --numstat "$x" -- "$first") == -* ]] && continue
    # A submodule or a symbolic link has no text to change.
    [[ $(g ls-tree "$x" -- "$first") == 100* ]] || continue
    echo "$x"
    return
  done < <(g rev-list --first-parent --no-merges --skip="$depth" --max-count=500 "$pin")
}

# Prints "branch<TAB>expected" for each test branch it makes.
make_branches() {
  local depth=$1 x=$2 parent first mode blob t c1 c2
  parent=$(g rev-parse "$x^")
  first=$(g diff-tree --no-commit-id -r --name-only "$x" | sed -n 1p)
  read -r mode _ blob _ < <(g ls-tree "$x" -- "$first")
  idx=$(mktemp)

  g update-ref "refs/heads/$branch_prefix/d$depth-merged" "$x"
  echo -e "$branch_prefix/d$depth-merged\tmerged"

  c1=$(g commit-tree "$x^{tree}" -p "$parent" -m "bench: change of $x")
  g update-ref "refs/heads/$branch_prefix/d$depth-rebased" "$c1"
  echo -e "$branch_prefix/d$depth-rebased\trebased"

  gi read-tree "$parent"
  gi update-index --add --cacheinfo "$mode,$blob,$first"
  t=$(gi write-tree)
  c1=$(g commit-tree "$t" -p "$parent" -m "bench: part 1 of $x")
  c2=$(g commit-tree "$x^{tree}" -p "$c1" -m "bench: part 2 of $x")
  g update-ref "refs/heads/$branch_prefix/d$depth-squashed" "$c2"
  echo -e "$branch_prefix/d$depth-squashed\tsquashed"

  gi read-tree "$x"
  blob=$({ g cat-file blob "$x:$first"; printf '\ngit-pare bench change\n'; } | g hash-object -w --stdin)
  gi update-index --cacheinfo "$mode,$blob,$first"
  t=$(gi write-tree)
  c1=$(g commit-tree "$t" -p "$parent" -m "bench: $x with one more line")
  g update-ref "refs/heads/$branch_prefix/d$depth-open" "$c1"
  echo -e "$branch_prefix/d$depth-open\tnone"

  rm -f "$idx"
}
