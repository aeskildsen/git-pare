#!/usr/bin/env bash
# Makes the repositories that the demo recordings use, in the folder $1:
#
#   $1/code/api   a repository with merged, rebased, squashed and stacked
#                 branches, and one branch that is not merged
#   $1/code/web   a second repository, and its remote
#
# The commit dates are relative to now, so the age column of git-pare is the
# same on each run. The script uses only git.

set -euo pipefail
dir=${1:?usage: setup.sh <folder>}
rm -rf "$dir"
mkdir -p "$dir/code" "$dir/remotes"

export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export GIT_AUTHOR_NAME="Sam Demo" GIT_AUTHOR_EMAIL="sam@example.invalid"
export GIT_COMMITTER_NAME="Sam Demo" GIT_COMMITTER_EMAIL="sam@example.invalid"

# ago <days>: the date of a commit.
ago() {
  local when
  when="$(date -d "$1 days ago" +%s) +0000"
  export GIT_AUTHOR_DATE=$when GIT_COMMITTER_DATE=$when
}

# commit <file> <text> <message> <days ago>
commit() {
  ago "$4"
  printf '%s\n' "$2" >>"$1"
  git add "$1"
  git commit -q -m "$3"
}

new_repo() {
  local name=$1
  git init -q -b main "$dir/remotes/$name.git" --bare
  git init -q -b main "$dir/code/$name"
  cd "$dir/code/$name"
  git remote add origin "$dir/remotes/$name.git"
}

new_repo api
commit README.md "# api" "Start the api" 90
commit src.py "def handler(): pass" "Add the handler" 80

git checkout -q -b feature/login
commit auth.py "def login(user): return user" "Add login" 60
commit auth.py "def logout(user): return None" "Add logout" 59
git checkout -q main
git merge -q --no-ff feature/login -m "Merge feature/login"

git checkout -q -b fix/typo main~1
commit README.md "Fix a typo in the docs" "Fix the typo" 45
git checkout -q main
ago 44
git cherry-pick fix/typo >/dev/null

git checkout -q -b feat/export
commit export.py "def export(rows): return rows" "Add export" 30
commit export.py "def to_json(rows): return rows" "Add JSON export" 29
git branch feat/export-csv
git checkout -q feat/export-csv
commit export.py "def to_csv(rows): return rows" "Add CSV export" 28
git checkout -q main
ago 25
git merge -q --squash feat/export-csv >/dev/null
git commit -q -m "Add export and CSV export (#12)"

git checkout -q -b wip/search main
commit search.py "def search(q): return []" "Start search" 6
git checkout -q main
commit src.py "def health(): return 'ok'" "Add a health check" 3
git push -q origin main

new_repo web
commit README.md "# web" "Start the web app" 70
git push -q origin main
git checkout -q -b feat/header
commit header.html "<h1>Title</h1>" "Add the header" 20
git checkout -q main
ago 18
git merge -q --squash feat/header >/dev/null
git commit -q -m "Add the header (#3)"
git push -q origin main
git checkout -q -b feat/footer
commit footer.html "<footer>2026</footer>" "Add the footer" 8
git push -q origin feat/footer
git checkout -q main
git branch -q fix/css
ago 5
git switch -q -c feat/menu main
commit menu.html "<nav>menu</nav>" "Start the menu" 5
git checkout -q main
ago 2
git merge -q --squash feat/footer >/dev/null
git commit -q -m "Add the footer (#4)"
git push -q origin main
git checkout -q feat/footer
