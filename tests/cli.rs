//! End-to-end tests: make scratch repositories with the git CLI, run the
//! git-pare binary on them and read its tab-separated output.

use std::path::Path;
use std::process::{Command, Output};
use tempfile::TempDir;

/// Newer versions of git start `git maintenance run --auto` in the background
/// after a commit or a fetch. It can write a commit-graph while a test runs,
/// or run while the test folder is removed. These settings turn it off.
const NO_MAINTENANCE: [(&str, &str); 5] = [
    ("GIT_CONFIG_COUNT", "2"),
    ("GIT_CONFIG_KEY_0", "maintenance.auto"),
    ("GIT_CONFIG_VALUE_0", "false"),
    ("GIT_CONFIG_KEY_1", "gc.auto"),
    ("GIT_CONFIG_VALUE_1", "0"),
];

fn git(dir: &Path, args: &[&str]) -> String {
    git_with(dir, args, &[])
}

/// Runs git with more environment variables.
fn git_with(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .envs(env.iter().copied())
        // Isolate the tests from the user's git configuration.
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .envs(NO_MAINTENANCE)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn init(dir: &Path) {
    git(dir, &["init", "-q", "-b", "main"]);
    commit(dir, "base.txt", "base\n", "base");
}

fn commit(dir: &Path, file: &str, content: &str, msg: &str) {
    std::fs::write(dir.join(file), content).unwrap();
    git(dir, &["add", file]);
    git(dir, &["commit", "-q", "-m", msg]);
}

fn new_repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    init(dir.path());
    dir
}

fn pare(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_git-pare"))
        .args(args)
        .arg(dir)
        // `--fetch` runs git, and git can start maintenance in the background.
        .envs(NO_MAINTENANCE)
        .output()
        .expect("git-pare runs")
}

/// (branch, how) for each line of git-pare's output.
fn found(dir: &Path) -> Vec<(String, String)> {
    let out = pare(dir, &[]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            assert_eq!(f.len(), 4, "line: {l}");
            (f[1].to_owned(), f[2].to_owned())
        })
        .collect()
}

fn pair(branch: &str, how: &str) -> (String, String) {
    (branch.to_owned(), how.to_owned())
}

/// A branch with two commits, and one unrelated commit on main after it.
fn diverged_feature(dir: &Path) {
    git(dir, &["checkout", "-q", "-b", "feat"]);
    commit(dir, "a.txt", "one\n", "a1");
    commit(dir, "a.txt", "one\ntwo\n", "a2");
    git(dir, &["checkout", "-q", "main"]);
    commit(dir, "other.txt", "other\n", "other");
}

#[test]
fn finds_merge_commit() {
    let repo = new_repo();
    let d = repo.path();
    git(d, &["checkout", "-q", "-b", "feat"]);
    commit(d, "a.txt", "a\n", "a");
    git(d, &["checkout", "-q", "main"]);
    git(d, &["merge", "-q", "--no-ff", "-m", "merge", "feat"]);
    assert_eq!(found(d), vec![pair("feat", "merged")]);
}

#[test]
fn finds_cherry_picked_commits() {
    let repo = new_repo();
    let d = repo.path();
    diverged_feature(d);
    git(d, &["cherry-pick", "main..feat"]);
    assert_eq!(found(d), vec![pair("feat", "rebased")]);
}

#[test]
fn finds_squash_merge() {
    let repo = new_repo();
    let d = repo.path();
    diverged_feature(d);
    git(d, &["merge", "-q", "--squash", "feat"]);
    git(d, &["commit", "-q", "-m", "squashed feat"]);
    assert_eq!(found(d), vec![pair("feat", "squashed")]);
}

#[test]
fn ignores_unmerged_branch() {
    let repo = new_repo();
    let d = repo.path();
    diverged_feature(d);
    assert_eq!(found(d), vec![]);
}

#[test]
fn ignores_branch_with_no_shared_history() {
    let repo = new_repo();
    let d = repo.path();
    git(d, &["checkout", "-q", "--orphan", "other"]);
    git(d, &["rm", "-rf", "-q", "."]);
    commit(d, "separate.txt", "separate\n", "separate");
    git(d, &["checkout", "-q", "main"]);
    assert_eq!(found(d), vec![]);
}

/// Two merge commits that each merge the other's parent have two merge bases.
/// A branch that adds a commit on top of one of them is not on the other.
#[test]
fn ignores_branch_when_histories_have_two_merge_bases() {
    let repo = new_repo();
    let d = repo.path();
    git(d, &["checkout", "-q", "-b", "left"]);
    commit(d, "left.txt", "left\n", "left");
    let left = git(d, &["rev-parse", "HEAD"]).trim().to_owned();
    git(d, &["checkout", "-q", "-b", "right", "main"]);
    commit(d, "right.txt", "right\n", "right");
    git(d, &["checkout", "-q", "left"]);
    git(
        d,
        &["merge", "-q", "--no-ff", "-m", "left takes right", "right"],
    );
    git(d, &["checkout", "-q", "right"]);
    git(
        d,
        &["merge", "-q", "--no-ff", "-m", "right takes left", &left],
    );
    commit(d, "more.txt", "more\n", "more work on right");
    git(d, &["checkout", "-q", "main"]);
    git(d, &["reset", "-q", "--hard", "left"]);
    git(d, &["branch", "-q", "-D", "left"]);
    assert_eq!(found(d), vec![]);
}

#[test]
fn ignores_partly_picked_branch() {
    let repo = new_repo();
    let d = repo.path();
    diverged_feature(d);
    git(d, &["cherry-pick", "feat~1"]);
    assert_eq!(found(d), vec![]);
}

#[test]
fn ignores_squash_with_later_work_on_branch() {
    let repo = new_repo();
    let d = repo.path();
    diverged_feature(d);
    git(d, &["merge", "-q", "--squash", "feat"]);
    git(d, &["commit", "-q", "-m", "squashed feat"]);
    git(d, &["checkout", "-q", "feat"]);
    commit(d, "a.txt", "one\ntwo\nthree\n", "a3");
    git(d, &["checkout", "-q", "main"]);
    assert_eq!(found(d), vec![]);
}

/// A stack of two branches: `lower` points at the first commit of `feat`.
fn stacked_feature(dir: &Path) {
    diverged_feature(dir);
    git(dir, &["branch", "lower", "feat~1"]);
}

#[test]
fn finds_branch_stacked_under_squashed_branch() {
    let repo = new_repo();
    let d = repo.path();
    stacked_feature(d);
    git(d, &["merge", "-q", "--squash", "feat"]);
    git(d, &["commit", "-q", "-m", "squashed feat"]);
    assert_eq!(
        found(d),
        vec![pair("feat", "squashed"), pair("lower", "stacked")]
    );
}

#[test]
fn ignores_branch_stacked_under_unmerged_branch() {
    let repo = new_repo();
    let d = repo.path();
    stacked_feature(d);
    assert_eq!(found(d), vec![]);
}

#[test]
fn ignores_branch_that_forks_from_squashed_branch() {
    let repo = new_repo();
    let d = repo.path();
    stacked_feature(d);
    git(d, &["checkout", "-q", "lower"]);
    commit(d, "b.txt", "b\n", "b");
    git(d, &["checkout", "-q", "main"]);
    git(d, &["merge", "-q", "--squash", "feat"]);
    git(d, &["commit", "-q", "-m", "squashed feat"]);
    assert_eq!(found(d), vec![pair("feat", "squashed")]);
}

#[test]
fn ignores_stacked_branch_whose_change_the_upper_branch_removed() {
    let repo = new_repo();
    let d = repo.path();
    git(d, &["checkout", "-q", "-b", "feat"]);
    commit(d, "a.txt", "a\n", "add a");
    git(d, &["branch", "lower"]);
    git(d, &["rm", "-q", "a.txt"]);
    git(d, &["commit", "-q", "-m", "remove a"]);
    commit(d, "b.txt", "b\n", "add b");
    git(d, &["checkout", "-q", "main"]);
    git(d, &["merge", "-q", "--squash", "feat"]);
    git(d, &["commit", "-q", "-m", "squashed feat"]);
    // The squash commit adds only b.txt. The change of `lower` (a.txt) is
    // not on main.
    assert_eq!(found(d), vec![pair("feat", "squashed")]);
}

#[test]
fn ignores_branch_whose_indentation_differs_from_main() {
    let repo = new_repo();
    let d = repo.path();
    commit(d, "c.yml", "a:\n  b: 1\n", "yaml");
    git(d, &["checkout", "-q", "-b", "feat"]);
    commit(d, "c.yml", "a:\n    b: 1\n", "indent with four spaces");
    git(d, &["checkout", "-q", "main"]);
    commit(d, "c.yml", "a:\n\tb: 1\n", "indent with a tab");
    // The text of the line is the same, but the indentation has a meaning in
    // YAML. The change of the branch is not on main.
    assert_eq!(found(d), vec![]);
}

/// Commits a file with or without the executable bit. The bit goes into the
/// index only, so the file is then written again from the index: the checkout
/// of another branch does not stop at a file that differs in its mode.
fn commit_mode(dir: &Path, file: &str, content: &str, executable: bool, msg: &str) {
    std::fs::write(dir.join(file), content).unwrap();
    git(dir, &["add", file]);
    let flag = if executable {
        "--chmod=+x"
    } else {
        "--chmod=-x"
    };
    git(dir, &["update-index", flag, file]);
    git(dir, &["commit", "-q", "-m", msg]);
    git(dir, &["checkout", "-q", "--", file]);
}

#[test]
fn ignores_branch_whose_mode_change_main_does_not_have() {
    let repo = new_repo();
    let d = repo.path();
    commit_mode(d, "s.sh", "x\n", false, "script");
    git(d, &["checkout", "-q", "-b", "feat"]);
    commit_mode(d, "s.sh", "x\n", true, "make it executable");
    git(d, &["checkout", "-q", "main"]);
    commit_mode(d, "s.sh", "x\ny\n", true, "edit and make executable");
    commit_mode(d, "s.sh", "x\ny\n", false, "remove the executable bit");
    // main has a commit that only changes the mode of the same file, in the
    // other direction. The branch makes the file executable; main does not.
    assert_eq!(found(d), vec![]);
}

#[test]
fn finds_mode_change_that_main_has() {
    let repo = new_repo();
    let d = repo.path();
    commit_mode(d, "s.sh", "x\n", false, "script");
    git(d, &["checkout", "-q", "-b", "feat"]);
    commit_mode(d, "s.sh", "x\n", true, "make it executable");
    git(d, &["checkout", "-q", "main"]);
    commit_mode(d, "s.sh", "x\n", true, "make it executable on main");
    assert_eq!(found(d), vec![pair("feat", "rebased")]);
}

#[test]
fn ignores_stacked_branch_whose_change_the_upper_branch_replaced() {
    let repo = new_repo();
    let d = repo.path();
    let lines = |extra: &str| format!("1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n{extra}");
    commit(d, "f.txt", &lines(""), "file");
    git(d, &["checkout", "-q", "-b", "feat"]);
    commit(d, "f.txt", &lines("lower\n"), "lower change");
    git(d, &["branch", "lower"]);
    commit(d, "f.txt", &lines("top\n"), "replace the lower change");
    git(d, &["checkout", "-q", "main"]);
    git(d, &["merge", "-q", "--squash", "feat"]);
    git(d, &["commit", "-q", "-m", "squashed feat"]);
    // The later commit of `feat` replaces the line of `lower` in the same
    // file. main has the new line, not the line of `lower`.
    assert_eq!(found(d), vec![pair("feat", "squashed")]);
}

#[test]
fn ignores_stacked_branch_whose_line_the_upper_branch_edited() {
    let repo = new_repo();
    let d = repo.path();
    commit(d, "f.txt", "1\n2\n3\n", "file");
    git(d, &["checkout", "-q", "-b", "feat"]);
    commit(d, "f.txt", "1\n2\n3\nfirst\nsecond\n", "lower change");
    git(d, &["branch", "lower"]);
    commit(d, "f.txt", "1\n2\n3\nfirst\nSECOND\n", "edit a line");
    git(d, &["checkout", "-q", "main"]);
    git(d, &["merge", "-q", "--squash", "feat"]);
    git(d, &["commit", "-q", "-m", "squashed feat"]);
    // main has "SECOND", not the line "second" of `lower`.
    assert_eq!(found(d), vec![pair("feat", "squashed")]);
}

#[test]
fn finds_stacked_branch_when_the_upper_branch_edits_elsewhere_in_the_file() {
    let repo = new_repo();
    let d = repo.path();
    let lines =
        |first: &str, last: &str| format!("{first}\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n{last}\n");
    commit(d, "f.txt", &lines("1", "13"), "file");
    git(d, &["checkout", "-q", "-b", "feat"]);
    commit(d, "f.txt", &lines("ONE", "13"), "lower change");
    git(d, &["branch", "lower"]);
    commit(d, "f.txt", &lines("ONE", "THIRTEEN"), "upper change");
    git(d, &["checkout", "-q", "main"]);
    git(d, &["merge", "-q", "--squash", "feat"]);
    git(d, &["commit", "-q", "-m", "squashed feat"]);
    assert_eq!(
        found(d),
        vec![pair("feat", "squashed"), pair("lower", "stacked")]
    );
}

/// A file with three runs of closing braces, and a line inserted in one of
/// them. `at` is the number of the run (0 to 2); the line goes after three
/// braces of the run.
fn braces_with_line_in_run(at: Option<usize>) -> String {
    let runs = [6, 8, 6];
    let mut lines = Vec::new();
    for (i, n) in runs.iter().enumerate() {
        for k in 0..*n {
            lines.push("}".to_owned());
            if at == Some(i) && k == 2 {
                lines.push("return X;".to_owned());
            }
        }
        lines.push(format!("mark{i}"));
    }
    lines.join("\n") + "\n"
}

#[test]
fn ignores_the_same_change_in_another_place_of_a_repetitive_file() {
    let repo = new_repo();
    let d = repo.path();
    commit(d, "f.txt", &braces_with_line_in_run(None), "file");
    git(d, &["checkout", "-q", "-b", "feat"]);
    commit(
        d,
        "f.txt",
        &braces_with_line_in_run(Some(2)),
        "line in the last run",
    );
    git(d, &["checkout", "-q", "main"]);
    commit(
        d,
        "f.txt",
        &braces_with_line_in_run(Some(0)),
        "line in the first run",
    );
    // The line and the three lines around it are the same in both commits,
    // but the change is in another place. The change of `feat` is not on
    // main.
    assert_eq!(found(d), vec![]);
}

#[test]
fn finds_a_cherry_pick_in_a_repetitive_file() {
    let repo = new_repo();
    let d = repo.path();
    commit(d, "f.txt", &braces_with_line_in_run(None), "file");
    git(d, &["checkout", "-q", "-b", "feat"]);
    commit(
        d,
        "f.txt",
        &braces_with_line_in_run(Some(2)),
        "line in the last run",
    );
    git(d, &["checkout", "-q", "main"]);
    commit(d, "other.txt", "other\n", "other");
    git(d, &["cherry-pick", "feat"]);
    // The lines around the change are not unique, so git-pare uses more
    // context to know the place. The same place gives the same result.
    assert_eq!(found(d), vec![pair("feat", "rebased")]);
}

/// Commits a file with these bytes.
fn commit_bytes(dir: &Path, file: &str, content: &[u8], msg: &str) {
    std::fs::write(dir.join(file), content).unwrap();
    git(dir, &["add", file]);
    git(dir, &["commit", "-q", "-m", msg]);
}

#[test]
fn ignores_a_binary_change_that_main_does_differently() {
    let repo = new_repo();
    let d = repo.path();
    commit_bytes(d, "b.dat", &[0, 1, 2], "binary file");
    git(d, &["checkout", "-q", "-b", "feat"]);
    commit_bytes(d, "b.dat", &[0, 1, 2, 3], "feat changes the file");
    git(d, &["checkout", "-q", "main"]);
    commit_bytes(d, "b.dat", &[0, 1, 2, 4], "main changes the file");
    assert_eq!(found(d), vec![]);
}

#[test]
fn finds_a_binary_change_that_main_has() {
    let repo = new_repo();
    let d = repo.path();
    commit_bytes(d, "b.dat", &[0, 1, 2], "binary file");
    git(d, &["checkout", "-q", "-b", "feat"]);
    commit_bytes(d, "b.dat", &[0, 1, 2, 3], "feat changes the file");
    git(d, &["checkout", "-q", "main"]);
    commit(d, "other.txt", "other\n", "other");
    git(d, &["cherry-pick", "feat"]);
    assert_eq!(found(d), vec![pair("feat", "rebased")]);
}

#[test]
fn does_not_list_the_base_branch() {
    let repo = new_repo();
    let d = repo.path();
    git(d, &["checkout", "-q", "-b", "integration"]);
    commit(d, "i.txt", "i\n", "integration work");
    git(d, &["branch", "old"]);
    git(d, &["checkout", "-q", "main"]);
    let out = pare(d, &["--base", "integration"]);
    assert!(out.status.success(), "{}", stderr(&out));
    // `old` is merged into the base. The base itself is not a stale branch.
    assert_eq!(lines(&out), vec!["old merged"]);
}

#[test]
fn finds_stacked_branch_when_the_upper_branch_edits_the_next_line() {
    let repo = new_repo();
    let d = repo.path();
    let file = |five: &str, six: &str| {
        let mut lines: Vec<String> = (1..=12).map(|n| n.to_string()).collect();
        lines[5] = six.to_owned();
        lines.insert(5, five.to_owned());
        lines.retain(|l| !l.is_empty());
        lines.join("\n") + "\n"
    };
    commit(
        d,
        "f.txt",
        &(1..=12).map(|n| format!("{n}\n")).collect::<String>(),
        "file",
    );
    git(d, &["checkout", "-q", "-b", "feat"]);
    commit(
        d,
        "f.txt",
        &file("L", "6"),
        "lower adds a line before line 6",
    );
    git(d, &["branch", "lower"]);
    commit(d, "f.txt", &file("L", "SIX"), "upper edits line 6");
    git(d, &["checkout", "-q", "main"]);
    git(d, &["merge", "-q", "--squash", "feat"]);
    git(d, &["commit", "-q", "-m", "squashed feat"]);
    // The later change touches the line after the added line, not the line
    // itself, so the change of `lower` is on main.
    assert_eq!(
        found(d),
        vec![pair("feat", "squashed"), pair("lower", "stacked")]
    );
}

#[test]
fn ignores_stacked_branch_whose_removal_the_upper_branch_replaced() {
    let repo = new_repo();
    let d = repo.path();
    commit(d, "f.txt", "1\n2\n3\n4\n5\n6\n", "file");
    git(d, &["checkout", "-q", "-b", "feat"]);
    commit(d, "f.txt", "1\n2\n4\n5\n6\n", "lower removes line 3");
    git(d, &["branch", "lower"]);
    commit(
        d,
        "f.txt",
        "1\n2\nnew\n4\n5\n6\n",
        "upper puts a line there",
    );
    git(d, &["checkout", "-q", "main"]);
    git(d, &["merge", "-q", "--squash", "feat"]);
    git(d, &["commit", "-q", "-m", "squashed feat"]);
    // A later change at the place of a removal can put the line back. When
    // that is possible, git-pare does not show the lower branch.
    assert_eq!(found(d), vec![pair("feat", "squashed")]);
}

#[test]
fn finds_squash_that_main_reverted_later() {
    let repo = new_repo();
    let d = repo.path();
    diverged_feature(d);
    git(d, &["merge", "-q", "--squash", "feat"]);
    git(d, &["commit", "-q", "-m", "squashed feat"]);
    git(d, &["revert", "--no-edit", "HEAD"]);
    // By design: the change was on main, and a later change on main
    // reverted it. A revert is a change like any other change.
    assert_eq!(found(d), vec![pair("feat", "squashed")]);
}

#[test]
fn finds_branch_without_commits_of_its_own() {
    let repo = new_repo();
    let d = repo.path();
    git(d, &["branch", "wip"]);
    // As `git branch --merged` does: the tip is on main.
    assert_eq!(found(d), vec![pair("wip", "merged")]);
}

#[test]
fn finds_squash_on_remote_when_local_main_is_behind() {
    let upstream = new_repo();
    let up = upstream.path();
    let clone = TempDir::new().unwrap();
    let cl = clone.path();
    git(cl, &["clone", "-q", up.to_str().unwrap(), "."]);

    git(cl, &["checkout", "-q", "-b", "feat"]);
    commit(cl, "a.txt", "one\n", "a1");
    commit(cl, "a.txt", "one\ntwo\n", "a2");
    git(cl, &["checkout", "-q", "main"]);

    // The forge squash-merges the branch; the clone only fetches.
    git(up, &["fetch", "-q", cl.to_str().unwrap(), "feat:feat"]);
    git(up, &["merge", "-q", "--squash", "feat"]);
    git(up, &["commit", "-q", "-m", "squashed feat"]);
    git(up, &["branch", "-q", "-D", "feat"]);
    git(cl, &["fetch", "-q"]);

    assert_eq!(found(cl), vec![pair("feat", "squashed")]);
}

/// An upstream repository and a clone of it. The clone has `feat` checked
/// out and local `main` behind. The upstream squash-merged `feat` after the
/// last fetch of the clone.
fn merged_after_last_fetch() -> (TempDir, TempDir) {
    let upstream = new_repo();
    let up = upstream.path();
    let clone = TempDir::new().unwrap();
    let cl = clone.path();
    git(cl, &["clone", "-q", up.to_str().unwrap(), "."]);

    git(cl, &["checkout", "-q", "-b", "feat"]);
    commit(cl, "a.txt", "one\n", "a1");
    commit(cl, "a.txt", "one\ntwo\n", "a2");
    git(cl, &["push", "-q", "origin", "feat"]);

    git(up, &["merge", "-q", "--squash", "feat"]);
    git(up, &["commit", "-q", "-m", "squashed feat"]);
    (upstream, clone)
}

#[test]
fn fetch_finds_merge_after_last_fetch() {
    let (_up, clone) = merged_after_last_fetch();
    let cl = clone.path();
    let main_before = git(cl, &["rev-parse", "main"]);

    assert_eq!(lines(&pare(cl, &[])), Vec::<String>::new());
    assert_eq!(lines(&pare(cl, &["--fetch"])), vec!["feat squashed"]);
    // The local branches do not move.
    assert_eq!(git(cl, &["rev-parse", "main"]), main_before);
}

#[test]
fn fetch_with_switch_deletes_checked_out_branch() {
    let (_up, clone) = merged_after_last_fetch();
    let cl = clone.path();
    let out = pare(cl, &["--fetch", "--delete", "--switch"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(current_branch(cl), "main");
    assert_eq!(git(cl, &["branch", "--list", "feat"]), "");
}

#[test]
fn fetch_keeps_unmerged_branch() {
    let (up, clone) = merged_after_last_fetch();
    let (up, cl) = (up.path(), clone.path());
    // The upstream has an unrelated commit, and `feat` has a new commit that
    // the upstream does not have.
    commit(up, "other.txt", "other\n", "other");
    commit(cl, "a.txt", "one\ntwo\nthree\n", "a3");
    assert_eq!(lines(&pare(cl, &["--fetch"])), Vec::<String>::new());
}

#[test]
fn fetch_failure_is_reported_and_check_goes_on() {
    let (up, clone) = squashed_on_remote();
    let cl = clone.path();
    drop(up);
    let out = pare(cl, &["--fetch"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot fetch origin"));
    assert_eq!(lines(&out), vec!["feat squashed"]);
}

#[test]
fn fetch_skips_repository_without_origin() {
    let repo = new_repo();
    let d = repo.path();
    let out = pare(d, &["--fetch"]);
    assert!(out.status.success());
    assert!(out.stderr.is_empty());
}

#[test]
fn delete_removes_stale_branches_only() {
    let repo = new_repo();
    let d = repo.path();
    diverged_feature(d);
    git(d, &["merge", "-q", "--squash", "feat"]);
    git(d, &["commit", "-q", "-m", "squashed feat"]);
    git(d, &["branch", "wip", "feat"]);
    git(d, &["checkout", "-q", "wip"]);
    commit(d, "b.txt", "b\n", "b");
    git(d, &["checkout", "-q", "main"]);

    let out = pare(d, &["--delete"]);
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.starts_with("deleted\t"), "{stdout}");
    assert_eq!(
        delete_fields(&stdout)[0][2..4],
        ["feat", "squashed"],
        "{stdout}"
    );
    let branches = git(d, &["branch", "--format=%(refname:short)"]);
    assert_eq!(branches.lines().collect::<Vec<_>>(), vec!["main", "wip"]);
}

#[test]
fn delete_keeps_checked_out_branch() {
    let repo = new_repo();
    let d = repo.path();
    diverged_feature(d);
    git(d, &["merge", "-q", "--squash", "feat"]);
    git(d, &["commit", "-q", "-m", "squashed feat"]);
    git(d, &["checkout", "-q", "feat"]);

    let out = pare(d, &["--delete"]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("checked out; not deleted"));
    assert!(git(d, &["branch", "--list", "feat"]).contains("feat"));
}

/// An upstream repository and a clone of it. The clone pushed `feat`, the
/// upstream squash-merged it but kept the branch, and the clone fetched.
fn squashed_on_remote() -> (TempDir, TempDir) {
    let upstream = new_repo();
    let up = upstream.path();
    let clone = TempDir::new().unwrap();
    let cl = clone.path();
    git(cl, &["clone", "-q", up.to_str().unwrap(), "."]);

    git(cl, &["checkout", "-q", "-b", "feat"]);
    commit(cl, "a.txt", "one\n", "a1");
    commit(cl, "a.txt", "one\ntwo\n", "a2");
    git(cl, &["push", "-q", "origin", "feat"]);
    git(cl, &["checkout", "-q", "main"]);

    git(up, &["merge", "-q", "--squash", "feat"]);
    git(up, &["commit", "-q", "-m", "squashed feat"]);
    git(cl, &["fetch", "-q"]);
    (upstream, clone)
}

/// The fields of each `deleted` line of the output in a pipe: event,
/// repository, branch, result, commit and note.
fn delete_fields(stdout: &str) -> Vec<Vec<&str>> {
    stdout
        .lines()
        .filter(|l| l.starts_with("deleted\t"))
        .map(|l| {
            let fields: Vec<&str> = l.split('\t').collect();
            assert_eq!(fields.len(), 6, "line: {l}");
            fields
        })
        .collect()
}

/// The local branch names of a repository.
fn branches(dir: &Path) -> Vec<String> {
    git(
        dir,
        &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
    )
    .lines()
    .map(str::to_owned)
    .collect()
}

/// `develop` and `release/1` point at the commit of `main`, so each is
/// merged. HEAD is on `main`.
fn merged_long_lived_branches(dir: &Path) {
    git(dir, &["branch", "develop"]);
    git(dir, &["branch", "-q", "release/1"]);
}

#[test]
fn keeps_develop_by_default() {
    let repo = new_repo();
    let d = repo.path();
    merged_long_lived_branches(d);
    assert_eq!(found(d), vec![pair("release/1", "merged")]);
    let out = pare(d, &["--delete"]);
    assert!(out.status.success());
    assert_eq!(branches(d), vec!["develop", "main"]);
}

#[test]
fn keeps_default_names_when_the_base_is_another_branch() {
    let repo = new_repo();
    let d = repo.path();
    git(d, &["checkout", "-q", "-b", "develop"]);
    commit(d, "d.txt", "d\n", "develop work");
    git(d, &["branch", "master"]);
    git(d, &["branch", "trunk", "main"]);
    // main, master and trunk are all behind develop, so they are merged.
    let out = pare(d, &["--base", "develop", "--delete"]);
    assert!(out.status.success());
    assert_eq!(branches(d), vec!["develop", "main", "master", "trunk"]);
}

#[test]
fn keeps_default_branch_with_another_name_when_the_base_is_another_branch() {
    let upstream = new_repo();
    let up = upstream.path();
    git(up, &["branch", "-m", "main", "stable"]);
    let clone = TempDir::new().unwrap();
    let cl = clone.path();
    git(cl, &["clone", "-q", up.to_str().unwrap(), "."]);
    git(cl, &["checkout", "-q", "-b", "work"]);
    commit(cl, "w.txt", "w\n", "work");
    let out = pare(cl, &["--base", "work", "--delete"]);
    assert!(out.status.success());
    assert_eq!(branches(cl), vec!["stable", "work"]);
}

#[test]
fn unprotect_deletes_a_default_name() {
    let repo = new_repo();
    let d = repo.path();
    merged_long_lived_branches(d);
    let out = pare(d, &["--delete", "--unprotect", "develop"]);
    assert!(out.status.success());
    assert_eq!(branches(d), vec!["main"]);
}

#[test]
fn unprotect_deletes_the_default_branch_of_the_remote() {
    let upstream = new_repo();
    let up = upstream.path();
    git(up, &["branch", "-m", "main", "stable"]);
    let clone = TempDir::new().unwrap();
    let cl = clone.path();
    git(cl, &["clone", "-q", up.to_str().unwrap(), "."]);
    git(cl, &["checkout", "-q", "-b", "work"]);
    commit(cl, "w.txt", "w\n", "work");
    let out = pare(cl, &["--base", "work", "--delete", "--unprotect", "stable"]);
    assert!(out.status.success());
    assert_eq!(branches(cl), vec!["work"]);
}

#[test]
fn protect_keeps_branches_that_match_a_glob() {
    let repo = new_repo();
    let d = repo.path();
    merged_long_lived_branches(d);
    git(d, &["branch", "hotfix-2"]);
    git(d, &["branch", "hotfix-22"]);
    let out = pare(d, &["--delete", "--protect", "release/*,hotfix-?"]);
    assert!(out.status.success());
    assert_eq!(
        branches(d),
        vec!["develop", "hotfix-2", "main", "release/1"]
    );
}

#[test]
fn protect_wins_over_unprotect() {
    let repo = new_repo();
    let d = repo.path();
    merged_long_lived_branches(d);
    let out = pare(
        d,
        &["--delete", "--protect", "develop", "--unprotect", "develop"],
    );
    assert!(out.status.success());
    assert_eq!(branches(d), vec!["develop", "main"]);
}

#[test]
fn keeps_develop_on_the_remote_by_default() {
    let upstream = new_repo();
    let up = upstream.path();
    git(up, &["branch", "develop"]);
    git(up, &["branch", "old-work"]);
    let clone = TempDir::new().unwrap();
    let cl = clone.path();
    git(cl, &["clone", "-q", up.to_str().unwrap(), "."]);
    let out = pare(cl, &["--remote", "origin", "--delete"]);
    assert!(out.status.success());
    assert_eq!(branches(up), vec!["develop", "main"]);
}

#[test]
fn unprotect_deletes_develop_on_the_remote() {
    let upstream = new_repo();
    let up = upstream.path();
    git(up, &["branch", "develop"]);
    let clone = TempDir::new().unwrap();
    let cl = clone.path();
    git(cl, &["clone", "-q", up.to_str().unwrap(), "."]);
    let out = pare(
        cl,
        &["--remote", "origin", "--delete", "--unprotect", "develop"],
    );
    assert!(out.status.success());
    assert_eq!(branches(up), vec!["main"]);
}

/// `feat` has two commits and is merged into `main`.
fn merged_feature_with_two_commits(dir: &Path) {
    git(dir, &["checkout", "-q", "-b", "feat"]);
    commit(dir, "a.txt", "one\n", "a1");
    commit(dir, "a.txt", "one\ntwo\n", "a2");
    git(dir, &["checkout", "-q", "main"]);
    git(dir, &["merge", "-q", "--no-ff", "-m", "merge", "feat"]);
}

/// Starts an interactive rebase of `feat` that stops after its first
/// commit. HEAD is then a commit, and the branch `feat` has its old tip.
fn stop_rebase_of_feature(dir: &Path) {
    git_with(
        dir,
        &["rebase", "-i", "main~1"],
        &[
            // A suffix after -i works with GNU sed and with BSD sed.
            ("GIT_SEQUENCE_EDITOR", "sed -i.bak s/^pick/edit/"),
            // No editor can open and wait for input.
            ("GIT_EDITOR", "true"),
        ],
    );
}

#[test]
fn keeps_branch_that_a_rebase_is_rewriting() {
    let repo = new_repo();
    let d = repo.path();
    merged_feature_with_two_commits(d);
    git(d, &["checkout", "-q", "feat"]);
    stop_rebase_of_feature(d);
    let out = pare(d, &["--delete"]);
    assert!(out.status.success());
    assert_eq!(branches(d), vec!["feat", "main"]);
}

#[test]
fn keeps_branch_that_a_rebase_in_a_linked_worktree_is_rewriting() {
    let repo = new_repo();
    let d = repo.path();
    merged_feature_with_two_commits(d);
    let linked = TempDir::new().unwrap();
    let wt = linked.path().join("wt");
    git(d, &["worktree", "add", "-q", wt.to_str().unwrap(), "feat"]);
    stop_rebase_of_feature(&wt);
    let out = pare(d, &["--delete"]);
    assert!(out.status.success());
    assert_eq!(branches(d), vec!["feat", "main"]);
}

#[test]
fn keeps_branch_that_a_bisect_started_on() {
    let repo = new_repo();
    let d = repo.path();
    merged_feature_with_two_commits(d);
    git(d, &["checkout", "-q", "feat"]);
    git(d, &["bisect", "start"]);
    git(d, &["bisect", "bad", "HEAD"]);
    git(d, &["bisect", "good", "HEAD~2"]);
    let out = pare(d, &["--delete"]);
    assert!(out.status.success());
    assert_eq!(branches(d), vec!["feat", "main"]);
}

/// An upstream with the merged branch `merged` and the open branch `open`.
fn upstream_with_two_branches() -> TempDir {
    let upstream = new_repo();
    let up = upstream.path();
    git(up, &["checkout", "-q", "-b", "merged"]);
    commit(up, "m.txt", "m\n", "merged work");
    git(up, &["checkout", "-q", "main"]);
    git(up, &["merge", "-q", "--no-ff", "-m", "merge", "merged"]);
    git(up, &["checkout", "-q", "-b", "open"]);
    commit(up, "o.txt", "o\n", "open work");
    git(up, &["checkout", "-q", "main"]);
    commit(up, "x.txt", "x\n", "later work on main");
    upstream
}

#[test]
fn shallow_clone_does_not_delete_an_open_branch() {
    let upstream = upstream_with_two_branches();
    let clone = TempDir::new().unwrap();
    let cl = clone.path();
    let url = format!("file://{}", upstream.path().display());
    git(
        cl,
        &[
            "clone",
            "-q",
            "--depth",
            "1",
            "--no-single-branch",
            &url,
            ".",
        ],
    );
    for branch in ["merged", "open"] {
        git(cl, &["branch", branch, &format!("origin/{branch}")]);
    }
    assert_eq!(git(cl, &["rev-parse", "--is-shallow-repository"]), "true\n");
    let out = pare(cl, &["--delete"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // The history is cut, so git-pare cannot prove that a branch is merged. It
    // keeps each branch.
    assert_eq!(branches(cl), vec!["main", "merged", "open"]);
}

#[test]
fn partial_clone_stops_with_a_message_and_deletes_nothing() {
    let upstream = upstream_with_two_branches();
    let up = upstream.path();
    git(up, &["config", "uploadpack.allowFilter", "true"]);
    let clone = TempDir::new().unwrap();
    let cl = clone.path();
    let url = format!("file://{}", up.display());
    git(
        cl,
        &[
            "clone",
            "-q",
            "--filter=blob:none",
            "--no-single-branch",
            &url,
            ".",
        ],
    );
    for branch in ["merged", "open"] {
        git(cl, &["branch", branch, &format!("origin/{branch}")]);
    }
    let out = pare(cl, &["--delete"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("partial clone"), "{}", stderr(&out));
    assert_eq!(branches(cl), vec!["main", "merged", "open"]);
}

#[test]
fn man_writes_the_manual_page() {
    let out = Command::new(env!("CARGO_BIN_EXE_git-pare"))
        .arg("--man")
        .output()
        .expect("git-pare runs");
    assert!(out.status.success());
    let page = String::from_utf8(out.stdout).unwrap();
    assert!(page.contains(".TH git-pare 1"), "{page}");
    assert!(page.contains(r"\-\-protect"), "{page}");
}

#[test]
fn failed_delete_does_not_hide_the_other_deletes() {
    let repo = new_repo();
    let d = repo.path();
    for name in ["a1", "b2", "c3"] {
        git(d, &["branch", name]);
    }
    // A lock file stops the delete of b2.
    std::fs::write(d.join(".git/refs/heads/b2.lock"), "").unwrap();
    let out = pare(d, &["--delete"]);
    assert!(!out.status.success());
    let stdout = String::from_utf8(out.stdout.clone()).unwrap();
    // The branches before and after the failed one are deleted, and each is
    // in the output with its commit, so the user can restore it.
    assert!(stdout.contains("a1") && stdout.contains("c3"), "{stdout}");
    assert!(
        stderr(&out).contains("cannot delete b2"),
        "{}",
        stderr(&out)
    );
    assert_eq!(branches(d), vec!["b2", "main"]);
}

#[test]
fn remote_keeps_branch_that_only_the_local_base_contains() {
    let upstream = TempDir::new().unwrap();
    let up = upstream.path();
    git(up, &["init", "-q", "--bare", "-b", "main"]);
    let clone = TempDir::new().unwrap();
    let cl = clone.path();
    git(cl, &["clone", "-q", up.to_str().unwrap(), "."]);
    commit(cl, "base.txt", "base\n", "base");
    git(cl, &["push", "-q", "origin", "main"]);
    git(cl, &["checkout", "-q", "-b", "feat"]);
    commit(cl, "a.txt", "a\n", "feature work");
    git(cl, &["push", "-q", "origin", "feat"]);
    git(cl, &["checkout", "-q", "main"]);
    // The merge is local. Nobody pushed it, so origin/main does not have it.
    git(cl, &["merge", "-q", "--no-ff", "-m", "merge", "feat"]);
    git(cl, &["fetch", "-q"]);

    let out = pare(cl, &["--remote", "origin", "--delete"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(branches(up), vec!["feat", "main"]);
    // The local branch is merged, so it can go.
    assert_eq!(branches(cl), vec!["main"]);
}

#[test]
fn scans_a_repository_once_when_a_linked_worktree_is_next_to_it() {
    let root = TempDir::new().unwrap();
    let main = root.path().join("r");
    let linked = root.path().join("r-wt");
    std::fs::create_dir(&main).unwrap();
    init(&main);
    for name in ["a1", "b2", "c3"] {
        git(&main, &["branch", name]);
    }
    git(
        &main,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "wt-branch",
            linked.to_str().unwrap(),
        ],
    );

    let out = pare(root.path(), &["--delete"]);
    assert!(out.status.success(), "{}", stderr(&out));
    // The only message is that the branch of the linked worktree stays,
    // because it is checked out. It appears once, not once for each scan.
    assert_eq!(stderr(&out).lines().count(), 1, "{}", stderr(&out));
    assert!(stderr(&out).contains("wt-branch"), "{}", stderr(&out));
    assert_eq!(branches(&main), vec!["main", "wt-branch"]);
    // Count the lines with the branch name in its field. The text `a1` can
    // also be the start of a commit id.
    let stdout = String::from_utf8(out.stdout).unwrap();
    let deleted_a1 = stdout
        .lines()
        .filter(|line| line.split('\t').nth(2) == Some("a1"))
        .count();
    assert_eq!(deleted_a1, 1, "{stdout}");
}

#[test]
fn scans_a_repository_once_when_the_path_is_given_twice() {
    let repo = new_repo();
    let d = repo.path();
    git(d, &["branch", "done"]);
    let out = Command::new(env!("CARGO_BIN_EXE_git-pare"))
        .arg(d)
        .arg(d)
        .output()
        .expect("git-pare runs");
    assert!(out.status.success());
    assert_eq!(String::from_utf8(out.stdout).unwrap().lines().count(), 1);
}

#[test]
fn says_when_a_path_has_no_repository() {
    let root = TempDir::new().unwrap();
    let bare = root.path().join("bare.git");
    std::fs::create_dir(&bare).unwrap();
    git(&bare, &["init", "-q", "--bare"]);
    let out = pare(&bare, &[]);
    assert!(out.status.success());
    assert!(
        stderr(&out).contains("no git repository found"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn fetch_does_not_prune_although_the_configuration_says_so() {
    let upstream = new_repo();
    let up = upstream.path();
    git(up, &["branch", "gone"]);
    let clone = TempDir::new().unwrap();
    let cl = clone.path();
    git(cl, &["clone", "-q", up.to_str().unwrap(), "."]);
    git(cl, &["config", "fetch.prune", "true"]);
    git(up, &["branch", "-q", "-D", "gone"]);

    let out = pare(cl, &["--fetch", "--remote", "origin"]);
    assert!(out.status.success(), "{}", stderr(&out));
    // The remote-tracking branch stays: the fetch changes no ref but the
    // ones that it updates.
    assert_eq!(lines(&out), vec!["origin/gone merged"]);
}

#[test]
fn delete_in_a_pipe_has_a_note_for_a_branch_without_commits() {
    let repo = new_repo();
    let d = repo.path();
    git(d, &["checkout", "-q", "-b", "done"]);
    commit(d, "a.txt", "a\n", "a");
    git(d, &["checkout", "-q", "main"]);
    git(d, &["merge", "-q", "--no-ff", "-m", "merge", "done"]);
    // A branch that was just made at the tip of main.
    git(d, &["branch", "wip"]);
    let out = pare(d, &["--delete"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let stdout = String::from_utf8(out.stdout).unwrap();
    let fields = delete_fields(&stdout);
    let note = |branch: &str| {
        fields
            .iter()
            .find(|f| f[2] == branch)
            .map(|f| f[5])
            .unwrap_or("missing")
    };
    assert_eq!(note("wip"), "no-commits", "{stdout}");
    assert_eq!(note("done"), "", "{stdout}");
    // The fifth field is the abbreviated commit to restore the branch. In a
    // small repository, git abbreviates to 7 characters.
    assert!(
        fields
            .iter()
            .all(|f| f[4].len() == 7 && f[4].chars().all(|c| c.is_ascii_hexdigit())),
        "{stdout}"
    );
}

#[test]
fn switch_says_that_the_deleted_branch_had_no_commits() {
    let repo = new_repo();
    let d = repo.path();
    git(d, &["checkout", "-q", "-b", "new-work"]);
    let out = pare(d, &["--delete", "--switch"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(current_branch(d), "main");
    assert!(git(d, &["branch", "--list", "new-work"]).is_empty());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(delete_fields(&stdout)[0][5], "no-commits", "{stdout}");
}

fn lines(out: &Output) -> Vec<String> {
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.split('\t').skip(1).take(2).collect::<Vec<_>>().join(" "))
        .collect()
}

#[test]
fn remote_lists_remote_branches() {
    let (_up, clone) = squashed_on_remote();
    let cl = clone.path();
    assert_eq!(lines(&pare(cl, &[])), vec!["feat squashed"]);
    // origin/main and origin/HEAD are not in the list.
    assert_eq!(
        lines(&pare(cl, &["--remote", "origin"])),
        vec!["feat squashed", "origin/feat squashed"]
    );
}

#[test]
fn remote_delete_removes_branch_on_remote() {
    let (upstream, clone) = squashed_on_remote();
    let (up, cl) = (upstream.path(), clone.path());

    let out = pare(cl, &["--remote", "origin", "--delete"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    let fields = delete_fields(&stdout);
    let remote = fields.iter().find(|f| f[2] == "origin/feat");
    assert_eq!(remote.map(|f| f[3]), Some("squashed"), "{stdout}");
    assert_eq!(git(up, &["branch", "--format=%(refname:short)"]), "main\n");
    // git push also removes the remote-tracking ref in the clone.
    assert_eq!(
        git(cl, &["branch", "-a", "--format=%(refname)"]),
        "refs/heads/main\nrefs/remotes/origin/HEAD\nrefs/remotes/origin/main\n"
    );
}

#[test]
fn remote_delete_keeps_branch_that_changed_after_fetch() {
    let (upstream, clone) = squashed_on_remote();
    let (up, cl) = (upstream.path(), clone.path());

    // Someone else adds a commit to feat on the remote.
    let other = TempDir::new().unwrap();
    let ot = other.path();
    git(ot, &["clone", "-q", up.to_str().unwrap(), "."]);
    git(ot, &["checkout", "-q", "feat"]);
    commit(ot, "a.txt", "one\ntwo\nthree\n", "a3");
    git(ot, &["push", "-q", "origin", "feat"]);

    let out = pare(cl, &["--remote", "origin", "--delete"]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("origin/feat not deleted"), "{stderr}");
    assert!(git(up, &["branch", "--list", "feat"]).contains("feat"));
}

/// Adds `n` commits to main with `git fast-import`. One commit for each
/// `git commit` call would make the test too slow.
fn many_commits(dir: &Path, n: usize) {
    let mut stream = String::new();
    for i in 0..n {
        let data = format!("{i}\n");
        let msg = format!("c{i}");
        stream.push_str(&format!(
            "commit refs/heads/main\n\
             committer Test <test@example.invalid> {} +0000\n\
             data {}\n{msg}\n",
            1_700_000_000 + i,
            msg.len()
        ));
        if i == 0 {
            stream.push_str("from refs/heads/main^0\n");
        }
        stream.push_str(&format!(
            "M 644 inline many.txt\ndata {}\n{data}\n",
            data.len()
        ));
    }
    let mut child = Command::new("git")
        .args(["fast-import", "--quiet"])
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdin(std::process::Stdio::piped())
        .spawn()
        .expect("git fast-import runs");
    use std::io::Write;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stream.as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success());
}

/// A repository where git-pare walks more than 5000 commits: an open branch
/// that forked before 6000 commits on main.
fn long_walk() -> TempDir {
    let repo = new_repo();
    let d = repo.path();
    git(d, &["checkout", "-q", "-b", "feat"]);
    commit(d, "a.txt", "a\n", "a");
    git(d, &["checkout", "-q", "main"]);
    many_commits(d, 6000);
    git(d, &["reset", "-q", "--hard"]);
    repo
}

/// More than 256 new commits on the base: git-pare divides the work on the
/// base commits between threads. The results must not change.
#[test]
fn finds_old_branches_below_a_long_history() {
    let repo = new_repo();
    let d = repo.path();
    git(d, &["checkout", "-q", "-b", "picked"]);
    commit(d, "a.txt", "a\n", "a");
    git(d, &["checkout", "-q", "main"]);
    git(d, &["checkout", "-q", "-b", "squash"]);
    commit(d, "b.txt", "b\n", "b1");
    commit(d, "b.txt", "b\nb\n", "b2");
    git(d, &["checkout", "-q", "main"]);
    git(d, &["checkout", "-q", "-b", "open"]);
    commit(d, "c.txt", "c\n", "c");
    git(d, &["checkout", "-q", "main"]);
    commit(d, "d.txt", "d\n", "d");
    git(d, &["cherry-pick", "picked"]);
    git(d, &["merge", "-q", "--squash", "squash"]);
    git(d, &["commit", "-q", "-m", "squashed"]);
    many_commits(d, 1000);
    git(d, &["reset", "-q", "--hard"]);
    git(d, &["commit-graph", "write", "--reachable"]);
    assert_eq!(
        found(d),
        vec![pair("picked", "rebased"), pair("squash", "squashed")]
    );
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn hints_at_commit_graph_after_long_walk() {
    let repo = long_walk();
    let out = pare(repo.path(), &[]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("without a commit-graph"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn no_commit_graph_hint_with_commit_graph() {
    let repo = long_walk();
    git(repo.path(), &["commit-graph", "write", "--reachable"]);
    let out = pare(repo.path(), &[]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stderr(&out), "");
}

#[test]
fn no_commit_graph_hint_after_short_walk() {
    let repo = long_walk();
    let d = repo.path();
    // A new branch on top of the long history: the walk is short.
    git(d, &["checkout", "-q", "-b", "new"]);
    commit(d, "b.txt", "b\n", "b");
    git(d, &["checkout", "-q", "main"]);
    git(d, &["branch", "-q", "-D", "feat"]);
    let out = pare(d, &[]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stderr(&out), "");
}

/// A repository where main is more than 1,000 commits ahead of the point where
/// the branches left it. Each way of getting into main is there once, and one
/// branch is not in main.
#[test]
fn finds_each_kind_of_branch_when_main_is_far_ahead() {
    let repo = new_repo();
    let d = repo.path();
    for (branch, file) in [
        ("merged", "m.txt"),
        ("rebased", "r.txt"),
        ("squashed", "s.txt"),
        ("open", "o.txt"),
    ] {
        git(d, &["checkout", "-q", "-b", branch, "main"]);
        commit(d, file, "one\n", &format!("{branch} 1"));
        commit(d, file, "one\ntwo\n", &format!("{branch} 2"));
    }
    git(d, &["checkout", "-q", "main"]);
    many_commits(d, 1500);
    git(d, &["reset", "-q", "--hard"]);
    git(d, &["merge", "-q", "--no-ff", "-m", "merge", "merged"]);
    git(d, &["cherry-pick", "main~1501..rebased"]);
    git(d, &["merge", "-q", "--squash", "squashed"]);
    git(d, &["commit", "-q", "-m", "squashed"]);
    let mut got = found(d);
    got.sort();
    assert_eq!(
        got,
        vec![
            pair("merged", "merged"),
            pair("rebased", "rebased"),
            pair("squashed", "squashed")
        ]
    );
}

/// Like the test with two merge bases, with a long history on main.
#[test]
fn ignores_branch_with_two_merge_bases_when_main_is_far_ahead() {
    let repo = new_repo();
    let d = repo.path();
    git(d, &["checkout", "-q", "-b", "left"]);
    commit(d, "left.txt", "left\n", "left");
    let left = git(d, &["rev-parse", "HEAD"]).trim().to_owned();
    git(d, &["checkout", "-q", "-b", "right", "main"]);
    commit(d, "right.txt", "right\n", "right");
    git(d, &["checkout", "-q", "left"]);
    git(
        d,
        &["merge", "-q", "--no-ff", "-m", "left takes right", "right"],
    );
    git(d, &["checkout", "-q", "right"]);
    git(
        d,
        &["merge", "-q", "--no-ff", "-m", "right takes left", &left],
    );
    commit(d, "more.txt", "more\n", "more work on right");
    git(d, &["checkout", "-q", "main"]);
    git(d, &["reset", "-q", "--hard", "left"]);
    git(d, &["branch", "-q", "-D", "left"]);
    many_commits(d, 1500);
    git(d, &["reset", "-q", "--hard"]);
    assert_eq!(found(d), vec![]);
}

#[test]
fn skips_repository_without_commits() {
    let dir = TempDir::new().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    let out = pare(dir.path(), &[]);
    assert!(out.status.success());
    assert!(out.stdout.is_empty() && out.stderr.is_empty());
}

#[test]
fn searches_directories_for_repositories() {
    let root = TempDir::new().unwrap();
    for name in ["one", "group/two"] {
        let d = root.path().join(name);
        std::fs::create_dir_all(&d).unwrap();
        init(&d);
        git(&d, &["branch", "done"]);
        commit(&d, "more.txt", "more\n", "more");
    }

    let out = pare(root.path(), &[]);
    let stdout = String::from_utf8(out.stdout).unwrap();
    let repos: Vec<&str> = stdout
        .lines()
        .map(|l| l.split('\t').next().unwrap())
        .collect();
    assert_eq!(repos.len(), 2, "{stdout}");
    // Path::ends_with compares whole components, so it also works with the
    // separator of Windows.
    assert!(Path::new(repos[0]).ends_with("group/two") && Path::new(repos[1]).ends_with("one"));

    let out = pare(root.path(), &["--depth", "1"]);
    assert_eq!(String::from_utf8(out.stdout).unwrap().lines().count(), 1);
}

/// stdout of git-pare with the layout for a person, without colour codes.
fn for_person(dir: &Path, args: &[&str]) -> (String, String) {
    let mut args = args.to_vec();
    args.extend(["--color", "always"]);
    let out = pare(dir, &args);
    let strip = |b: &[u8]| {
        let s = String::from_utf8_lossy(b).into_owned();
        let mut plain = String::new();
        let mut in_code = false;
        for c in s.chars() {
            match (in_code, c) {
                (false, '\x1b') => in_code = true,
                (true, 'm') => in_code = false,
                (false, c) => plain.push(c),
                _ => {}
            }
        }
        plain
    };
    (strip(&out.stdout), strip(&out.stderr))
}

#[test]
fn groups_branches_by_repository() {
    let repo = new_repo();
    let d = repo.path();
    git(d, &["branch", "done"]);
    commit(d, "more.txt", "more\n", "more");

    let out = pare(d, &["--color", "always"]);
    let stdout = String::from_utf8(out.stdout).unwrap();
    let name = d.file_name().unwrap().to_str().unwrap();
    assert!(
        stdout.starts_with(&format!("\x1b[1m{name}\x1b[0m  ")),
        "{stdout}"
    );

    let (stdout, _) = for_person(d, &[]);
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(lines[0].starts_with(&format!("{name}  ")), "{stdout}");
    assert!(lines[1].starts_with("  done  merged  "), "{stdout}");
    assert_eq!(lines[2], "");
    assert_eq!(lines[3], "1 stale branch. Run with --delete to remove it.");
}

#[test]
fn says_when_nothing_is_stale() {
    let repo = new_repo();
    let (stdout, _) = for_person(repo.path(), &[]);
    assert_eq!(stdout, "No stale branches in 1 repository.\n");
}

#[test]
fn delete_shows_kept_branch_in_group() {
    let repo = new_repo();
    let d = repo.path();
    git(d, &["branch", "done"]);
    git(d, &["checkout", "-q", "-b", "current"]);

    let (stdout, stderr) = for_person(d, &["--delete"]);
    assert!(stderr.is_empty(), "{stderr}");
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(
        lines[1].starts_with("  deleted  done     merged  was "),
        "{stdout}"
    );
    assert!(
        lines[2].starts_with("  kept     current  merged  checked out"),
        "{stdout}"
    );
    assert_eq!(
        lines[4],
        "Deleted 1 branch. Kept 1 checked-out branch. \
         Run with --switch to switch away and delete it."
    );
}

/// The id after "was " in the first `deleted` line.
fn deleted_id(stdout: &str) -> &str {
    let line = stdout
        .lines()
        .find(|l| l.starts_with("  deleted  "))
        .expect("a deleted line");
    line.rsplit("was ").next().unwrap().trim()
}

#[test]
fn deleted_branch_shows_the_id_that_git_shows() {
    let repo = new_repo();
    let d = repo.path();
    git(d, &["branch", "done"]);
    commit(d, "more.txt", "more\n", "more");
    let expected = git(d, &["rev-parse", "--short", "done"]);

    let (stdout, stderr) = for_person(d, &["--delete"]);
    assert!(stderr.is_empty(), "{stderr}");
    assert_eq!(deleted_id(&stdout), expected.trim(), "{stdout}");
    assert_eq!(expected.trim().len(), 7);
}

#[test]
fn deleted_branch_id_follows_core_abbrev() {
    let repo = new_repo();
    let d = repo.path();
    git(d, &["config", "core.abbrev", "12"]);
    git(d, &["branch", "done"]);
    commit(d, "more.txt", "more\n", "more");
    let expected = git(d, &["rev-parse", "--short", "done"]);

    let (stdout, stderr) = for_person(d, &["--delete"]);
    assert!(stderr.is_empty(), "{stderr}");
    assert_eq!(deleted_id(&stdout), expected.trim(), "{stdout}");
    assert_eq!(expected.trim().len(), 12);
}

#[test]
fn delete_hint_skips_linked_worktree() {
    let repo = new_repo();
    let d = repo.path();
    git(d, &["branch", "done"]);
    let wt = TempDir::new().unwrap();
    let wt_path = wt.path().join("wt");
    git(
        d,
        &["worktree", "add", "-q", wt_path.to_str().unwrap(), "done"],
    );

    let (stdout, _) = for_person(d, &["--delete"]);
    let last = stdout.lines().last().unwrap();
    assert_eq!(
        last, "Deleted 0 branches. Kept 1 checked-out branch.",
        "{stdout}"
    );
}

#[test]
fn switch_refused_has_no_hint() {
    let repo = on_squashed_feature();
    std::fs::write(repo.path().join("a.txt"), "edited\n").unwrap();
    let (stdout, _) = for_person(repo.path(), &["--delete", "--switch"]);
    let last = stdout.lines().last().unwrap();
    assert_eq!(
        last, "Deleted 0 branches. Kept 1 checked-out branch.",
        "{stdout}"
    );
}

/// A repository where `feat` is squash-merged into main and checked out.
fn on_squashed_feature() -> TempDir {
    let repo = new_repo();
    let d = repo.path();
    diverged_feature(d);
    git(d, &["merge", "-q", "--squash", "feat"]);
    git(d, &["commit", "-q", "-m", "squashed feat"]);
    git(d, &["checkout", "-q", "feat"]);
    repo
}

fn current_branch(dir: &Path) -> String {
    git(dir, &["branch", "--show-current"]).trim().to_owned()
}

#[test]
fn switch_needs_delete() {
    let repo = new_repo();
    let out = pare(repo.path(), &["--switch"]);
    assert!(!out.status.success());
}

#[test]
fn switch_moves_to_base_and_deletes() {
    let repo = on_squashed_feature();
    let d = repo.path();

    let out = pare(d, &["--delete", "--switch"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(lines[0].starts_with("switched\t"), "{stdout}");
    assert!(lines[0].ends_with("\tmain"), "{stdout}");
    assert!(lines[1].starts_with("deleted\t"), "{stdout}");
    assert_eq!(delete_fields(&stdout)[0][2], "feat", "{stdout}");
    assert_eq!(current_branch(d), "main");
    assert!(git(d, &["branch", "--list", "feat"]).is_empty());
}

#[test]
fn switch_uses_explicit_base() {
    let repo = new_repo();
    let d = repo.path();
    git(d, &["branch", "develop"]);
    git(d, &["checkout", "-q", "-b", "done"]);

    let out = pare(d, &["--delete", "--switch", "--base", "develop"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(current_branch(d), "develop");
    assert!(git(d, &["branch", "--list", "done"]).is_empty());
}

#[test]
fn switch_refuses_uncommitted_change() {
    let repo = on_squashed_feature();
    let d = repo.path();
    std::fs::write(d.join("a.txt"), "edited\n").unwrap();

    let out = pare(d, &["--delete", "--switch"]);
    assert!(out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("not switched: changes are not committed"),
        "{stderr}"
    );
    assert_eq!(current_branch(d), "feat");
    assert_eq!(
        std::fs::read_to_string(d.join("a.txt")).unwrap(),
        "edited\n"
    );
}

#[test]
fn switch_refuses_staged_change() {
    let repo = on_squashed_feature();
    let d = repo.path();
    std::fs::write(d.join("new.txt"), "new\n").unwrap();
    git(d, &["add", "new.txt"]);

    let out = pare(d, &["--delete", "--switch"]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("changes are not committed"));
    assert_eq!(current_branch(d), "feat");
}

#[test]
fn switch_ignores_untracked_file() {
    let repo = on_squashed_feature();
    let d = repo.path();
    std::fs::write(d.join("notes.txt"), "mine\n").unwrap();

    let out = pare(d, &["--delete", "--switch"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(current_branch(d), "main");
    assert_eq!(
        std::fs::read_to_string(d.join("notes.txt")).unwrap(),
        "mine\n"
    );
}

#[test]
fn switch_refuses_operation_in_progress() {
    let repo = on_squashed_feature();
    let d = repo.path();
    git(d, &["bisect", "start"]);

    let out = pare(d, &["--delete", "--switch"]);
    assert!(out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("a bisect is in progress"), "{stderr}");
    assert_eq!(current_branch(d), "feat");
}

#[test]
fn switch_refuses_remote_only_base() {
    let (_upstream, clone) = squashed_on_remote();
    let cl = clone.path();
    git(cl, &["checkout", "-q", "feat"]);
    git(cl, &["branch", "-q", "-D", "main"]);

    let out = pare(cl, &["--delete", "--switch"]);
    assert!(out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("the base branch is not a local branch"),
        "{stderr}"
    );
    assert_eq!(current_branch(cl), "feat");
}

#[test]
fn switch_leaves_linked_worktree() {
    let repo = new_repo();
    let d = repo.path();
    git(d, &["branch", "done"]);
    let wt = TempDir::new().unwrap();
    let wt_path = wt.path().join("wt");
    git(
        d,
        &["worktree", "add", "-q", wt_path.to_str().unwrap(), "done"],
    );

    let out = pare(d, &["--delete", "--switch"]);
    assert!(out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("done is merged, but it is checked out; not deleted\n"),
        "{stderr}"
    );
    assert_eq!(current_branch(&wt_path), "done");
}

#[test]
fn switch_shows_in_group() {
    let repo = on_squashed_feature();
    let (stdout, stderr) = for_person(repo.path(), &["--delete", "--switch"]);
    assert!(stderr.is_empty(), "{stderr}");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines[1], "  switched to main", "{stdout}");
    assert!(
        lines[2].starts_with("  deleted  feat  squashed  was "),
        "{stdout}"
    );
}

#[test]
fn says_that_a_branch_has_no_commits_of_its_own() {
    let repo = new_repo();
    let d = repo.path();
    git(d, &["branch", "wip"]);
    let (listed, _) = for_person(d, &[]);
    assert!(listed.contains("no commits of its own"), "{listed}");
    let (deleted, _) = for_person(d, &["--delete"]);
    assert!(deleted.contains("no commits of its own"), "{deleted}");
    assert!(git(d, &["branch", "--list", "wip"]).is_empty());
}

#[test]
fn the_manual_page_in_the_repository_is_up_to_date() {
    let out = Command::new(env!("CARGO_BIN_EXE_git-pare"))
        .arg("--man")
        .output()
        .unwrap();
    assert!(out.status.success());
    let file = include_str!("../man/git-pare.1");
    assert!(
        String::from_utf8(out.stdout).unwrap() == file,
        "man/git-pare.1 is out of date: run `just man`"
    );
}

/// A project repository, a fork of it (a bare repository) and a clone of the
/// fork with the remotes `origin` (the fork) and `upstream` (the project). The
/// clone pushed `feat` to both, the project squash-merged it but kept the
/// branch, and the clone fetched only `upstream`, so `origin/main` is behind.
fn squashed_on_upstream() -> (TempDir, TempDir, TempDir) {
    let project = new_repo();
    let pr = project.path();
    let fork = TempDir::new().unwrap();
    let fk = fork.path();
    git(fk, &["clone", "-q", "--bare", pr.to_str().unwrap(), "."]);
    let clone = TempDir::new().unwrap();
    let cl = clone.path();
    git(cl, &["clone", "-q", fk.to_str().unwrap(), "."]);
    git(cl, &["remote", "add", "upstream", pr.to_str().unwrap()]);

    git(cl, &["checkout", "-q", "-b", "feat"]);
    commit(cl, "a.txt", "one\n", "a1");
    commit(cl, "a.txt", "one\ntwo\n", "a2");
    git(cl, &["push", "-q", "origin", "feat"]);
    git(cl, &["push", "-q", "upstream", "feat"]);
    git(cl, &["checkout", "-q", "main"]);

    git(pr, &["merge", "-q", "--squash", "feat"]);
    git(pr, &["commit", "-q", "-m", "squashed feat"]);
    git(cl, &["fetch", "-q", "upstream"]);
    (project, fork, clone)
}

#[test]
fn only_origin_is_the_base_remote_without_options() {
    let (_project, _fork, clone) = squashed_on_upstream();
    // origin/main is behind, so the merge on the project is not visible.
    assert!(lines(&pare(clone.path(), &[])).is_empty());
}

#[test]
fn base_remote_gives_the_base_branch() {
    let (_project, _fork, clone) = squashed_on_upstream();
    let out = pare(clone.path(), &["--base-remote", "upstream"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(lines(&out), vec!["feat squashed"]);
}

#[test]
fn remote_checks_the_branches_of_another_remote_against_the_base_remote() {
    let (_project, _fork, clone) = squashed_on_upstream();
    let out = pare(
        clone.path(),
        &["--base-remote", "upstream", "--remote", "origin"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(
        lines(&out),
        vec!["feat squashed", "origin/feat squashed"],
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

#[test]
fn remote_delete_deletes_only_on_the_chosen_remote() {
    let (project, fork, clone) = squashed_on_upstream();
    let out = pare(
        clone.path(),
        &[
            "--base-remote",
            "upstream",
            "--remote",
            "origin",
            "--delete",
        ],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(git(fork.path(), &["branch", "--list", "feat"]).is_empty());
    // The project keeps its branch: git-pare only reads from the base remote.
    assert!(git(project.path(), &["branch", "--list", "feat"]).contains("feat"));
}

#[test]
fn fetch_fetches_the_base_remote_and_the_remote_of_remote() {
    let (project, _fork, clone) = squashed_on_upstream();
    let cl = clone.path();
    // A new commit on the project that the clone has not fetched.
    git(project.path(), &["branch", "-q", "newer", "main"]);
    let out = pare(
        cl,
        &["--fetch", "--base-remote", "upstream", "--remote", "origin"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(git(cl, &["branch", "-r", "--list", "upstream/newer"]).contains("newer"));
}

#[test]
fn remote_names_a_remote_that_does_not_exist() {
    let repo = new_repo();
    let out = pare(repo.path(), &["--remote", "nowhere"]);
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("no remote nowhere"),
        "{}",
        stderr(&out)
    );
}
