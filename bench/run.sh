#!/usr/bin/env bash
# Correctness and speed check of git-pare on public repositories with known
# answers. Run it in the dev shell: nix develop -c bench/run.sh [name...]
#
# For each repository in bench/repos.tsv, the script makes a clone without a
# work tree and sets the default branch to the pinned commit. Then, for each
# depth N, it selects a real commit X about N commits below the tip and makes
# four test branches from it:
#
#   bench/dN-merged    the commit X itself            expected: merged
#   bench/dN-rebased   a new commit with the change   expected: rebased
#                      of X, on the parent of X
#   bench/dN-squashed  the change of X in two commits expected: squashed
#   bench/dN-open      the change of X plus one line  expected: not found
#
# The history above X is real, so later commits can change the same lines
# again. Each repository is measured with a split commit-graph, a single-file
# commit-graph and no commit-graph, because git libraries differ in which
# formats they read, and the graph can change the time a lot.
#
# Environment:
#   PARE          the git-pare binary to measure (default: a release build of
#                 this checkout)
#   BENCH_LABEL   name of the measured build in the results (default: the
#                 short commit of this checkout)
#   BENCH_CACHE   folder for the clones and results
#                 (default: $XDG_CACHE_HOME/git-pare-bench)
#   BENCH_DEPTHS  depths for the test branches (default: 10 100 1000 10000)
#   BENCH_GRAPHS  commit-graph variants (default: split single none)
#   BENCH_RUNS    timed runs per case, after one warm-up run (default: 3)
#   GIT_TRIM      the git-trim command. If it is set, the script times git-trim
#                 with --dry-run on the same clone too, for the same branches
#                 (the path of the binary: `nix run` adds its own start time)

set -euo pipefail
# printf reads numbers in the locale format; some locales use a decimal comma.
export LC_ALL=C

here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
cache=${BENCH_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/git-pare-bench}
read -r -a depths <<<"${BENCH_DEPTHS:-10 100 1000 10000}"
read -r -a graphs <<<"${BENCH_GRAPHS:-split single none}"
runs=${BENCH_RUNS:-3}

if [[ -z ${PARE:-} ]]; then
  cargo build --release --quiet --manifest-path "$root/Cargo.toml"
  PARE=$root/target/release/git-pare
  dirty=$(git -C "$root" diff --quiet HEAD -- src Cargo.toml Cargo.lock || echo "-dirty")
  label=${BENCH_LABEL:-$(git -C "$root" rev-parse --short HEAD)$dirty}
else
  label=${BENCH_LABEL:-$(basename "$PARE")}
fi

source "$here/lib.sh"

mkdir -p "$cache/results"
stamp=$(date +%Y-%m-%dT%H%M)
results=$cache/results/$stamp-$label.tsv
printf 'label\trepo\tcommits\tgraph\tmean_s\tstddev_s\tpeak_mib\tcorrect\tcases\ttrim_s\ttrim_mib\n' >"$results"
summary=()


set_graph() {
  rm -f "$repo/.git/objects/info/commit-graph"
  rm -rf "$repo/.git/objects/info/commit-graphs"
  case $1 in
    single) g commit-graph write --reachable --no-progress ;;
    split) g commit-graph write --reachable --split --no-progress ;;
    none) ;;
    *) echo "unknown commit-graph variant: $1" >&2; exit 2 ;;
  esac
}

# Compares the output of git-pare with the expected results. Prints the number
# of correct cases and a line for each wrong one.
check() {
  local expected=$1 out correct=0 total=0 branch want got
  if ! out=$("$PARE" "$repo"); then
    echo "git-pare failed on $repo" >&2
    return 1
  fi
  while IFS=$'\t' read -r branch want; do
    got=$(awk -F'\t' -v b="$branch" '$2 == b { print $3 }' <<<"$out")
    got=${got:-none}
    total=$((total + 1))
    if [[ $got == "$want" ]]; then
      correct=$((correct + 1))
    else
      echo "   WRONG $branch: expected $want, got $got" >&2
    fi
  done <<<"$expected"
  # No other branch exists, so any other line is a false result.
  while IFS=$'\t' read -r _ branch got _; do
    [[ -z $branch || $branch == bench/* ]] && continue
    total=$((total + 1))
    echo "   WRONG $branch: expected nothing, got $got" >&2
  done <<<"$out"
  echo "$correct $total"
}

selected=("$@")
while IFS=$'\t' read -r name url branch pin; do
  [[ -z $name || $name == \#* ]] && continue
  if ((${#selected[@]})) && [[ ! " ${selected[*]} " == *" $name "* ]]; then
    continue
  fi
  prepare_clone "$name" "$url" "$branch" "$pin"
  commits=$(g rev-list --count "$pin")
  echo "== $name: $commits commits at ${pin:0:10}"

  expected=""
  for depth in "${depths[@]}"; do
    if ((depth >= commits)); then
      continue
    fi
    x=$(pick_commit "$depth" "$pin")
    if [[ -z $x ]]; then
      echo "   no usable commit near depth $depth" >&2
      continue
    fi
    expected+=$(make_branches "$depth" "$x")$'\n'
  done
  expected=${expected%$'\n'}

  for graph in "${graphs[@]}"; do
    set_graph "$graph"
    # A command substitution (not a process substitution) lets set -e stop
    # the script when git-pare fails.
    result=$(check "$expected")
    read -r correct total <<<"$result"
    csv=$(mktemp)
    hyperfine --shell=none --style=none --warmup 1 --runs "$runs" \
      --export-csv "$csv" "$PARE $repo" >/dev/null
    # Find the columns by name: the CSV layout changed in hyperfine 2.
    read -r mean stddev mem < <(awk -F, '
      NR == 1 { for (i = 1; i <= NF; i++) col[$i] = i; next }
      {
        scale = ($col["time_wall_clock_unit"] == "ms") ? 0.001 : 1
        printf "%.3f %.3f %.0f\n", $col["time_wall_clock_mean"] * scale,
          $col["time_wall_clock_stddev"] * scale,
          $col["memory_peak_resident_mean"] / 1048576
      }' "$csv")
    rm -f "$csv"
    # git-trim, on the same clone and the same branches. It needs the folder
    # as its working directory, so a shell runs it (a few ms are added).
    tmean=- tmem=-
    if [[ -n ${GIT_TRIM:-} ]]; then
      csv=$(mktemp)
      hyperfine --shell=bash --style=none --warmup 1 --runs "$runs" --export-csv "$csv" \
        "cd '$repo' && $GIT_TRIM --no-update --dry-run --no-confirm --bases '$branch' --delete local" \
        >/dev/null
      read -r tmean tmem < <(awk -F, '
        NR == 1 { for (i = 1; i <= NF; i++) col[$i] = i; next }
        {
          scale = ($col["time_wall_clock_unit"] == "ms") ? 0.001 : 1
          printf "%.3f %.0f\n", $col["time_wall_clock_mean"] * scale,
            $col["memory_peak_resident_mean"] / 1048576
        }' "$csv")
      rm -f "$csv"
    fi
    printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$label" "$name" "$commits" "$graph" \
      "$mean" "$stddev" "$mem" "$correct" "$total" "$tmean" "$tmem" >>"$results"
    line=$(printf '%-14s %7d commits  %-7s %8.3f s ± %6.3f  %5d MiB  %2d/%-2d correct' \
      "$name" "$commits" "$graph" "$mean" "$stddev" "$mem" "$correct" "$total")
    [[ $tmean != - ]] && line+=$(printf '   git-trim %8.3f s %5d MiB' "$tmean" "$tmem")
    echo "   $line"
    summary+=("$line")
  done
done <"$here/repos.tsv"

echo
echo "git-pare $label"
printf '%s\n' "${summary[@]}"
echo "Results: $results"
