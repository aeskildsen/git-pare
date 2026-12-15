#!/usr/bin/env bash
# Differential check of git-pare against git itself. Run it in the dev shell:
# nix develop -c bench/compare.sh [name...]
#
# The benchmark (run.sh) takes its expected results from how it builds each
# test branch. This script asks git as well. For many real commits X of the
# repositories in bench/repos.tsv it makes these branches:
#
#   cmp/dN-merged    the commit X itself
#   cmp/dN-rebased   a new commit with the change of X, on the parent of X
#   cmp/dN-squashed  the change of X in two commits
#   cmp/dN-open      the change of X plus one line
#   cmp/dN-ws        the change of X, with a space added at the end of each line
#                    that X adds to its first file
#
# For each branch, git gives its own answer (the "oracle"):
#
#   merged    git merge-base --is-ancestor: the tip is in the default branch
#   rebased   git cherry: each commit of the branch has an equivalent commit
#             in the default branch
#   squashed  git cherry, for the whole change of the branch as one commit
#   none      none of the above
#
# git cherry ignores whitespace, git-pare does not. So for the `ws` branches
# the oracle says "found" and git-pare says "none". That is expected.
#
# The script compares git-pare with the oracle, and the oracle with the way
# that the branch was built. It prints each case where they differ:
#
#   DANGER    git-pare finds a branch that the oracle does not find. This can
#             delete work that is not on the default branch.
#   MISS      git-pare does not find a branch that the oracle finds.
#   BUILD     the oracle does not agree with the way that the branch was built.
#   KIND      both find the branch, with a different result.
#   STRICT    a `ws` branch that git-pare does not find (expected).
#
# The exit status is 1 if there is a DANGER, a MISS or a BUILD case.
#
# Environment (the settings of run.sh also apply, see there):
#   COMPARE_SAMPLES    commits for each repository (default: 40)
#   COMPARE_MAX_DEPTH  the deepest commit, counted from the tip (default: 1500)
#   PARE               the git-pare binary (default: a release build of this
#                      checkout)

set -euo pipefail
export LC_ALL=C

here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
cache=${BENCH_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/trim-bench}
samples=${COMPARE_SAMPLES:-40}
max_depth=${COMPARE_MAX_DEPTH:-1500}

if [[ -z ${PARE:-} ]]; then
  cargo build --release --quiet --manifest-path "$root/Cargo.toml"
  PARE=$root/target/release/git-pare
fi

branch_prefix=cmp
source "$here/lib.sh"

mkdir -p "$cache/results"
results=$cache/results/compare-$(date +%Y-%m-%dT%H%M).tsv
printf 'repo\tbranch\tcommit\tbuilt\toracle\tgit_pare\tclass\n' >"$results"

# The branch `ws`: the change of $2 in the first file has a space at the end
# of each added line. Prints nothing if the commit adds no line to that file.
make_whitespace_branch() {
  local depth=$1 x=$2 parent first mode blob lines variant t c
  parent=$(g rev-parse "$x^")
  first=$(g diff-tree --no-commit-id -r --name-only "$x" | sed -n 1p)
  read -r mode _ blob _ < <(g ls-tree "$x" -- "$first")
  # The numbers of the lines that X adds, from the hunk headers.
  if g cat-file -e "$parent:$first" 2>/dev/null; then
    lines=$(g diff -U0 "$parent:$first" "$x:$first" | awk '
      /^@@/ {
        split($3, p, ","); start = substr(p[1], 2) + 0
        count = (p[2] == "") ? 1 : p[2] + 0
        for (i = 0; i < count; i++) print start + i
      }')
  else
    # A new file: each line is an added line.
    lines=$(g cat-file blob "$blob" | awk '{ print NR }')
  fi
  [[ -z $lines ]] && return 0
  variant=$(g cat-file blob "$blob" | awk -v list="$lines" '
    BEGIN { n = split(list, a, "\n"); for (i = 1; i <= n; i++) add[a[i]] = 1 }
    (FNR in add) { print $0 " "; next }
    { print }' | g hash-object -w --stdin)
  idx=$(mktemp)
  gi read-tree "$x"
  gi update-index --cacheinfo "$mode,$variant,$first"
  t=$(gi write-tree)
  rm -f "$idx"
  c=$(g commit-tree "$t" -p "$parent" -m "bench: $x with whitespace added")
  g update-ref "refs/heads/$branch_prefix/d$depth-ws" "$c"
  echo "$branch_prefix/d$depth-ws"
}

# The answer of git for the branch $1 against the commit $2.
oracle() {
  local branch=$1 pin=$2 out net mb
  if g merge-base --is-ancestor "$branch" "$pin"; then
    echo merged
    return
  fi
  out=$(g cherry "$pin" "$branch")
  if [[ -n $out ]] && ! grep -q '^+' <<<"$out"; then
    echo rebased
    return
  fi
  # The whole change of the branch as one commit on its merge base.
  mb=$(g merge-base "$pin" "$branch")
  net=$(g commit-tree "$branch^{tree}" -p "$mb" -m "net change of $branch")
  out=$(g cherry "$pin" "$net")
  if [[ -n $out ]] && ! grep -q '^+' <<<"$out"; then
    echo squashed
    return
  fi
  echo none
}

# What the branch name says about how it was built.
built_as() {
  case $1 in
    *-merged) echo merged ;;
    *-rebased) echo rebased ;;
    *-squashed) echo squashed ;;
    *) echo none ;;
  esac
}

bad=0
selected=("$@")
while IFS=$'\t' read -r name url branch pin; do
  [[ -z $name || $name == \#* ]] && continue
  if ((${#selected[@]})) && [[ ! " ${selected[*]} " == *" $name "* ]]; then
    continue
  fi
  prepare_clone "$name" "$url" "$branch" "$pin"
  g commit-graph write --reachable --no-progress
  echo "== $name: $(g rev-list --count "$pin") commits at ${pin:0:10}"

  commits=()
  seen=" "
  for ((i = 0; i < samples; i++)); do
    depth=$((5 + i * (max_depth - 5) / samples))
    x=$(pick_commit "$depth" "$pin")
    [[ -z $x || $seen == *" $x "* ]] && continue
    seen+="$x "
    make_branches "$depth" "$x" >/dev/null
    make_whitespace_branch "$depth" "$x" >/dev/null
    commits+=("$depth:$x")
  done

  # git-pare reads all the branches in one run.
  declare -A found=()
  while IFS=$'\t' read -r _ b how _; do
    found[$b]=$how
  done < <("$PARE" "$repo")

  counts=(0 0 0 0 0 0 0)   # agree danger miss build kind strict cases
  while read -r b; do
    d=${b#"$branch_prefix"/d}
    d=${d%%-*}
    x=
    for c in "${commits[@]}"; do [[ ${c%%:*} == "$d" ]] && x=${c#*:}; done
    kind=${b##*-}
    built=$(built_as "$b")
    ora=$(oracle "$b" "$pin")
    got=${found[$b]:-none}
    class=agree
    if [[ $got != none && $ora == none ]]; then
      class=DANGER
    elif [[ $got == none && $ora != none ]]; then
      if [[ $kind == ws ]]; then class=STRICT; else class=MISS; fi
    elif [[ $kind != ws && $ora != "$built" ]]; then
      class=BUILD
    elif [[ $got != "$ora" ]]; then
      class=KIND
    fi
    counts[6]=$((counts[6] + 1))
    case $class in
      agree) counts[0]=$((counts[0] + 1)) ;;
      DANGER) counts[1]=$((counts[1] + 1)); bad=1 ;;
      MISS) counts[2]=$((counts[2] + 1)); bad=1 ;;
      BUILD) counts[3]=$((counts[3] + 1)); bad=1 ;;
      KIND) counts[4]=$((counts[4] + 1)) ;;
      STRICT) counts[5]=$((counts[5] + 1)) ;;
    esac
    printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$name" "$b" "$x" "$built" "$ora" "$got" "$class" >>"$results"
    if [[ $class != agree && $class != STRICT ]]; then
      echo "   $class $b (commit ${x:0:10}): built $built, git says $ora, git-pare says $got"
    fi
  done < <(g for-each-ref --format='%(refname:short)' "refs/heads/$branch_prefix/")
  unset found
  printf '   %d cases: %d agree, %d DANGER, %d MISS, %d BUILD, %d KIND, %d STRICT (expected)\n' \
    "${counts[6]}" "${counts[0]}" "${counts[1]}" "${counts[2]}" "${counts[3]}" "${counts[4]}" "${counts[5]}"
done <"$here/repos.tsv"

echo
echo "Results: $results"
exit $bad
