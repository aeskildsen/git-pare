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
#   STRICT    a `ws` branch that git-pare does not find, or a branch that the
#             list of fixed cases records as `conservative` or `coincidence`
#             (all expected).
#
#   TRIM      git-trim (the third opinion, see below) does not agree with git.
#   GOLDEN    git-pare differs from bench/golden.tsv.
#
# The exit status is 1 if there is a DANGER, a MISS, a BUILD or a GOLDEN case.
#
# git-trim is a separate program with its own idea of "merged". Set GIT_TRIM
# to its command (for example "nix run nixpkgs#git-trim --") and the script asks
# it too, with --dry-run, so that it changes nothing. It ignores whitespace as
# git cherry does.
#
# bench/golden.tsv lists the cases whose result is fixed and does not depend
# on git-pare: the way the branch was built, git, and git-trim agree on it.
# git-pare must give that result. A case where git-pare is stricter than both
# (whitespace) or does not show a branch because its place is not clear is in
# the list too, with its reason. GOLDEN=write makes the list from this run. It
# replaces the whole list, so it does not take repository names. It needs
# GIT_TRIM, and it writes nothing after a DANGER or TRIM case. A MISS or BUILD
# case that the list does not have yet is a new exception (basis
# `conservative` or `coincidence`). Read each one that the script shows, and
# then set GOLDEN_ACCEPT_NEW=1 to accept them.
#
# Environment (the settings of run.sh also apply, see there):
#   COMPARE_SAMPLES    commits for each repository (default: 40)
#   COMPARE_MAX_DEPTH  the deepest commit, counted from the tip (default: 1500)
#   PARE               the git-pare binary (default: a release build of this
#                      checkout)
#   GIT_TRIM           the git-trim command (default: not used)
#   GOLDEN             "write" to write bench/golden.tsv
#   GOLDEN_ACCEPT_NEW  1 to write new exceptions to bench/golden.tsv

set -euo pipefail
export LC_ALL=C

here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
cache=${BENCH_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/git-pare-bench}
if [[ ${GOLDEN:-} == write && $# -gt 0 ]]; then
  echo "GOLDEN=write replaces the whole list, so it runs for all repositories: give no names" >&2
  exit 2
fi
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
printf 'repo\tbranch\tcommit\tbuilt\toracle\tgit_trim\tgit_pare\tclass\n' >"$results"
golden=$here/golden.tsv
declare -A pinned=() pbasis=()
if [[ -f $golden ]]; then
  while IFS=$'\t' read -r r c k e why; do
    [[ $r == \#* || -z $r ]] && continue
    pinned[$r/$c/$k]=$e
    pbasis[$r/$c/$k]=$why
  done <"$golden"
fi
new_golden=$(mktemp)
printf '# repo\tcommit\tkind\texpected\tbasis\n' >"$new_golden"
unpinned=0
# Cases that must stop GOLDEN=write, and exceptions that the list does not have.
blocking=0
new_exceptions=0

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

  # git-trim lists the local branches that it would delete.
  declare -A trims=()
  if [[ -n ${GIT_TRIM:-} ]]; then
    while read -r b; do
      trims[$b]=1
    done < <(cd "$repo" && $GIT_TRIM --no-update --dry-run --no-confirm \
      --bases "$branch" --delete local 2>&1 |
      awk '/^Delete merged local branches:/ { f = 1; next } /^[^ ]/ { f = 0 } f && $1 == "-" { print $2 }')
  fi

  counts=(0 0 0 0 0 0 0 0 0)   # agree danger miss build kind strict cases trim golden
  while read -r b; do
    d=${b#"$branch_prefix"/d}
    d=${d%%-*}
    x=
    for c in "${commits[@]}"; do [[ ${c%%:*} == "$d" ]] && x=${c#*:}; done
    kind=${b##*-}
    built=$(built_as "$b")
    ora=$(oracle "$b" "$pin")
    got=${found[$b]:-none}
    if [[ -n ${GIT_TRIM:-} ]]; then
      if [[ -n ${trims[$b]:-} ]]; then tr=found; else tr=none; fi
    else
      tr=-
    fi
    class=agree
    if [[ $got != none && $ora == none ]]; then
      class=DANGER
    elif [[ $got == none && $ora != none ]]; then
      if [[ $kind == ws || ${pbasis[$name/$x/$kind]:-} == conservative ]]; then
        class=STRICT
      else
        class=MISS
      fi
    elif [[ $kind != ws && $ora != "$built" ]]; then
      if [[ ${pbasis[$name/$x/$kind]:-} == coincidence ]]; then class=STRICT; else class=BUILD; fi
    elif [[ $got != "$ora" ]]; then
      class=KIND
    fi
    # The expected result of git-pare, and why, for the list of fixed cases.
    basis=
    expected=$built
    if [[ $kind == ws ]]; then
      expected=none
      if [[ $ora != none ]]; then basis=strict; elif [[ $class == agree ]]; then basis=agree; fi
    elif [[ $class == MISS || ( $class == STRICT && $kind != ws && $got == none ) ]]; then
      expected=none
      basis=conservative
    elif [[ $class == BUILD || ( $class == STRICT && $kind != ws ) ]]; then
      # The history has the change in another form too, so git says another kind.
      expected=$ora
      basis=coincidence
    elif [[ $class == agree ]]; then
      basis=agree
    fi
    if [[ $tr != - && -n $basis ]]; then
      # git-trim must say the same as git: found for all but the open branch.
      if [[ $ora == none && $tr == found ]] || [[ $ora != none && $tr == none ]]; then
        echo "   TRIM $b (commit ${x:0:10}): git says $ora, git-trim says $tr"
        counts[7]=$((counts[7] + 1)); blocking=$((blocking + 1))
        basis=
      fi
    fi
    if [[ -n $basis && $tr != - ]]; then
      printf '%s\t%s\t%s\t%s\t%s\n' "$name" "$x" "$kind" "$expected" "$basis" >>"$new_golden"
    fi
    key=$name/$x/$kind
    if [[ $basis == conservative || $basis == coincidence ]] &&
      [[ ${pinned[$key]:-} != "$expected" || ${pbasis[$key]:-} != "$basis" ]]; then
      echo "   NEW EXCEPTION $b (commit ${x:0:10}): $basis, git says $ora, git-pare says $got"
      new_exceptions=$((new_exceptions + 1))
    fi
    if [[ -n ${pinned[$key]:-} ]]; then
      if [[ ${pinned[$key]} != "$got" ]]; then
        echo "   GOLDEN $b (commit ${x:0:10}): the list says ${pinned[$key]}, git-pare says $got"
        counts[8]=$((counts[8] + 1)); bad=1
      fi
    else
      unpinned=$((unpinned + 1))
    fi
    counts[6]=$((counts[6] + 1))
    case $class in
      agree) counts[0]=$((counts[0] + 1)) ;;
      DANGER) counts[1]=$((counts[1] + 1)); bad=1; blocking=$((blocking + 1)) ;;
      MISS) counts[2]=$((counts[2] + 1)); bad=1 ;;
      BUILD) counts[3]=$((counts[3] + 1)); bad=1 ;;
      KIND) counts[4]=$((counts[4] + 1)) ;;
      STRICT) counts[5]=$((counts[5] + 1)) ;;
    esac
    printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$name" "$b" "$x" "$built" "$ora" "$tr" "$got" "$class" >>"$results"
    if [[ $class != agree && $class != STRICT ]]; then
      echo "   $class $b (commit ${x:0:10}): built $built, git says $ora, git-pare says $got"
    fi
  done < <(g for-each-ref --format='%(refname:short)' "refs/heads/$branch_prefix/")
  unset found trims
  printf '   %d cases: %d agree, %d DANGER, %d MISS, %d BUILD, %d KIND, %d STRICT (expected), %d TRIM, %d GOLDEN\n' \
    "${counts[6]}" "${counts[0]}" "${counts[1]}" "${counts[2]}" "${counts[3]}" "${counts[4]}" "${counts[5]}" \
    "${counts[7]}" "${counts[8]}"
done <"$here/repos.tsv"

echo
if [[ ${GOLDEN:-} == write ]]; then
  if [[ -z ${GIT_TRIM:-} ]]; then echo "GOLDEN=write needs GIT_TRIM" >&2; exit 2; fi
  if ((blocking > 0)); then
    echo "bench/golden.tsv is not written: $blocking DANGER or TRIM cases (see above)" >&2
    rm -f "$new_golden"
    exit 1
  fi
  if ((new_exceptions > 0)) && [[ ${GOLDEN_ACCEPT_NEW:-} != 1 ]]; then
    echo "bench/golden.tsv is not written: $new_exceptions new exceptions (see NEW EXCEPTION above)." >&2
    echo "Read each one. If it is correct, run again with GOLDEN_ACCEPT_NEW=1." >&2
    rm -f "$new_golden"
    exit 1
  fi
  sort -u "$new_golden" >"$golden.tmp" && { head -n1 "$new_golden"; grep -v '^#' "$golden.tmp"; } >"$golden"
  rm -f "$golden.tmp"
  echo "Wrote $(grep -vc '^#' "$golden") cases to bench/golden.tsv"
elif ((unpinned > 0)); then
  echo "$unpinned cases are not in bench/golden.tsv"
fi
rm -f "$new_golden"
echo "Results: $results"
exit $bad
