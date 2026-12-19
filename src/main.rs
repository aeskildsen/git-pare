//! git-pare: list local git branches whose change is already on the default
//! branch, also after a rebase or squash merge. With `--delete`, remove them.

mod detect;
mod output;
mod protect;

use anyhow::{Context, Result, bail};
use clap::{CommandFactory, Parser, ValueEnum};
use detect::{Detector, How};
use gix::ObjectId;
use gix::bstr::ByteSlice;
use protect::Protection;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{SystemTime, UNIX_EPOCH};

/// The remote that gives the base branch, if `--base-remote` is not set.
const DEFAULT_REMOTE: &str = "origin";

/// Above this number of walked commits, git-pare tells the user to write a
/// commit-graph if the repository has none. Below it, the check is fast
/// without a commit-graph.
const GRAPH_HINT_COMMITS: usize = 5000;

#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum ColorWhen {
    /// Colour on a terminal, if the NO_COLOR variable is not set.
    Auto,
    /// Always colour, and always use the layout for a terminal.
    Always,
    /// Never colour.
    Never,
}

/// List local git branches that are already merged into the base branch,
/// also by rebase or squash merge.
///
/// Each PATH is a repository, or a directory to search for repositories.
/// git-pare reads only local refs; use --fetch, or run `git fetch` first, to
/// compare with the newest remote state.
///
/// A branch is stale if the base branch already has all of its changes. The
/// base branch is the default branch of the repository, unless you use --base.
/// git-pare never deletes the base branch, the checked-out branch (unless you
/// use --switch) or a protected branch.
///
/// The details are in https://github.com/aeskildsen/git-pare/tree/main/docs
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// Repositories, or directories that contain repositories.
    #[arg(default_value = ".")]
    paths: Vec<PathBuf>,

    /// Delete the branches that git-pare finds. A branch that is checked out
    /// stays.
    #[arg(short, long)]
    delete: bool,

    /// With --delete: if the branch of the worktree at PATH is stale, switch
    /// it to the base branch first, then delete the stale branch. git-pare does
    /// not switch a worktree with changes that are not committed.
    #[arg(short, long, requires = "delete")]
    switch: bool,

    /// Fetch from the base remote (and from the remote of --remote) before
    /// the check, so that a merge on the forge is visible although the local
    /// base branch is behind. git-pare changes only the remote-tracking refs,
    /// not the local branches.
    #[arg(short, long)]
    fetch: bool,

    /// Also check the branches of this remote, from the last fetch. With
    /// --delete, delete them on the remote. A remote branch that changed after
    /// the last fetch stays.
    #[arg(short, long, value_name = "NAME")]
    remote: Option<String>,

    /// The remote that gives the base branch: the remote copy of the base
    /// branch is NAME/<base>. git-pare only reads from this remote.
    #[arg(long, value_name = "NAME", default_value = DEFAULT_REMOTE)]
    base_remote: String,

    /// Use this branch as the base branch, not the default branch.
    #[arg(short, long, value_name = "BRANCH")]
    base: Option<String>,

    /// Never delete the branches that match these names. A name can have `*`
    /// (any characters) and `?` (one character); separate names with a
    /// comma. git-pare already protects the default branch and the branches
    /// main, master, trunk and develop.
    #[arg(long, value_name = "NAMES", value_delimiter = ',')]
    protect: Vec<String>,

    /// Allow git-pare to delete the branches that match these names, although
    /// git-pare protects them without this option. A name from --protect stays
    /// protected.
    #[arg(long, value_name = "NAMES", value_delimiter = ',')]
    unprotect: Vec<String>,

    /// How many directory levels below each PATH to search for repositories.
    #[arg(long, default_value_t = 2)]
    depth: usize,

    /// When to colour the output.
    #[arg(long, alias = "colour", value_name = "WHEN", default_value = "auto")]
    color: ColorWhen,

    /// Write the manual page in roff format to stdout, and do nothing else.
    /// `git pare --help` opens this page if man finds it.
    #[arg(long)]
    man: bool,
}

struct Found {
    branch: String,
    how: How,
    time: i64,
    /// True if the tip of the branch is the tip of the base that it was
    /// compared with: the branch has no commits of its own.
    empty: bool,
}

struct Deleted {
    found: Found,
    /// The abbreviated last commit, to restore the branch.
    tip: String,
}

struct Kept {
    found: Found,
    /// Why `--switch` did not switch away from the branch.
    why: Option<String>,
    /// True if the branch is checked out in the worktree at the path, so
    /// that `--switch` can switch away from it.
    here: bool,
}

#[derive(Default)]
struct RepoResult {
    found: Vec<Found>,
    deleted: Vec<Deleted>,
    /// Stale branches that stay because they are checked out.
    kept: Vec<Kept>,
    /// The branch that `--switch` changed the worktree to.
    switched: Option<String>,
    /// Lines for stderr.
    errors: Vec<String>,
    /// Advice for stderr. It does not change the exit status.
    hints: Vec<String>,
    failed: bool,
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    if cli.man {
        return match clap_mangen::Man::new(Cli::command()).render(&mut std::io::stdout()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("git-pare: {e}");
                ExitCode::FAILURE
            }
        };
    }

    let mut repos = Vec::new();
    for path in &cli.paths {
        if !path.is_dir() {
            eprintln!("git-pare: {}: not a directory", path.display());
            return ExitCode::from(2);
        }
        let before = repos.len();
        find_repos(path, cli.depth, &mut repos);
        if repos.len() == before {
            // A bare repository has no `.git` folder, so the search skips it.
            eprintln!(
                "git-pare: {}: no git repository found (a bare repository is not supported)",
                path.display()
            );
        }
    }
    let repos = one_path_per_repository(repos);

    let mut results: Vec<(PathBuf, RepoResult)> = repos
        .par_iter()
        .map(|path| {
            let name = path.display().to_string();
            let result = scan(path, &name, &cli).unwrap_or_else(|e| RepoResult {
                errors: vec![format!(
                    "git-pare: {name}: {e:#}{}",
                    partial_clone_note(path, &cli)
                )],
                failed: true,
                ..Default::default()
            });
            (path.clone(), result)
        })
        .collect();
    results.sort_by(|a, b| a.0.cmp(&b.0));

    let stdout = std::io::stdout();
    let terminal = stdout.is_terminal();
    let for_person = terminal || cli.color == ColorWhen::Always;
    let painter = output::Painter {
        remote: cli.remote.clone(),
        colour: match cli.color {
            ColorWhen::Always => true,
            ColorWhen::Never => false,
            ColorWhen::Auto => {
                terminal && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty())
            }
        },
    };

    let mut failed = false;
    for (path, r) in &results {
        for line in r.errors.iter().chain(&r.hints) {
            eprintln!("{line}");
        }
        // The output for a person shows these in the group of the repository.
        if !for_person {
            for k in &r.kept {
                let why = k
                    .why
                    .as_ref()
                    .map_or_else(String::new, |w| format!("; not switched: {w}"));
                eprintln!(
                    "git-pare: {}: {} is {}, but it is checked out; not deleted{why}",
                    path.display(),
                    k.found.branch,
                    k.found.how.as_str()
                );
            }
        }
        failed |= r.failed;
    }

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let mut out = stdout.lock();
    let written = match (for_person, cli.delete) {
        (true, false) => output::list(&mut out, &painter, &results, now),
        (true, true) => output::deleted(&mut out, &painter, &results),
        (false, false) => print_tsv(&mut out, &results, now),
        (false, true) => results.iter().try_for_each(|(path, r)| {
            if let Some(to) = &r.switched {
                writeln!(out, "switched\t{}\t{to}", path.display())?;
            }
            r.deleted.iter().try_for_each(|d| {
                // The fields: event, repository, branch, result, the commit to
                // restore the branch, and a note if the branch had no commits.
                writeln!(
                    out,
                    "deleted\t{}\t{}\t{}\t{}\t{}",
                    path.display(),
                    d.found.branch,
                    d.found.how.as_str(),
                    d.tip,
                    if d.found.empty { "no-commits" } else { "" }
                )
            })
        }),
    };
    // A closed pipe (for example `git-pare | head`) is not an error.
    if let Err(e) = written
        && e.kind() != std::io::ErrorKind::BrokenPipe
    {
        eprintln!("git-pare: {e}");
        failed = true;
    }

    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Adds `path` if it is a repository. If not, searches its subdirectories,
/// down to `depth` levels. The search does not go into a repository, a
/// hidden directory or a symbolic link.
fn find_repos(path: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if path.join(".git").exists() {
        out.push(path.to_path_buf());
        return;
    }
    if depth == 0 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return;
    };
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| e.path())
        .collect();
    dirs.sort();
    for dir in dirs {
        find_repos(&dir, depth - 1, out);
    }
}

/// Keeps one path for each repository. A linked worktree has its own path, but
/// it shares the branches with the main worktree, and two scans of the same
/// branches would delete them at the same time. The main worktree is preferred.
/// A path that cannot be opened stays: the scan reports the error.
fn one_path_per_repository(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut by_repository: HashMap<PathBuf, PathBuf> = HashMap::new();
    let mut unreadable = Vec::new();
    for path in paths {
        let key = gix::open(&path)
            .ok()
            .and_then(|repo| std::fs::canonicalize(repo.common_dir()).ok());
        let Some(key) = key else {
            unreadable.push(path);
            continue;
        };
        match by_repository.get(&key) {
            // The main worktree has a `.git` folder; a linked one has a file.
            Some(kept) if kept.join(".git").is_dir() => {}
            _ if path.join(".git").is_dir() => {
                by_repository.insert(key, path);
            }
            Some(_) => {}
            None => {
                by_repository.insert(key, path);
            }
        }
    }
    let mut paths: Vec<PathBuf> = by_repository.into_values().chain(unreadable).collect();
    paths.sort();
    paths.dedup();
    paths
}

/// A branch to classify. For a remote branch, `name` has the remote prefix
/// (`origin/feat`).
struct Candidate {
    name: String,
    tip: ObjectId,
    remote: bool,
}

impl Candidate {
    /// The branch name on the remote, without the remote prefix.
    fn remote_name(&self, remote: &str) -> &str {
        &self.name[remote.len() + 1..]
    }
}

fn scan(path: &Path, name: &str, cli: &Cli) -> Result<RepoResult> {
    let mut repo = gix::open(path).context("cannot open repository")?;
    let mut result = RepoResult::default();

    let base_remote = cli.base_remote.as_str();
    if let Some(remote) = cli.remote.as_deref()
        && repo.find_remote(remote).is_err()
    {
        bail!("no remote {remote}");
    }

    // A failed fetch is not fatal: the check then uses the refs from the
    // last fetch, which can miss a branch but does not find a wrong one.
    if cli.fetch {
        let mut fetched = false;
        let mut remotes = vec![base_remote];
        remotes.extend(cli.remote.as_deref().filter(|r| *r != base_remote));
        for remote in remotes {
            if repo.find_remote(remote).is_err() {
                continue;
            }
            match fetch(path, remote) {
                Ok(()) => fetched = true,
                Err(why) => {
                    result
                        .errors
                        .push(format!("git-pare: {name}: cannot fetch {remote}: {why}"));
                    result.failed = true;
                }
            }
        }
        // Read the repository again, to see the new refs.
        if fetched {
            repo = gix::open(path).context("cannot open repository")?;
        }
    }

    let mut candidates = Vec::new();
    let remote_prefix = cli.remote.as_deref().map(|r| format!("{r}/"));
    let refs = repo.references()?;
    let local = refs.local_branches()?.map(|r| (r, false));
    let remote = refs.remote_branches()?.map(|r| (r, true));
    for (reference, remote) in local.chain(remote) {
        if remote && remote_prefix.is_none() {
            continue;
        }
        let reference = reference?;
        // A symbolic ref such as origin/HEAD has no object id. A name that is
        // not UTF-8 cannot go into the output, so git-pare does not check it.
        let Some(tip) = reference.try_id() else {
            continue;
        };
        let Ok(name) = reference.name().shorten().to_str() else {
            continue;
        };
        if !remote || remote_prefix.as_ref().is_some_and(|p| name.starts_with(p)) {
            candidates.push(Candidate {
                name: name.to_owned(),
                tip: tip.detach(),
                remote,
            });
        }
    }
    // A new repository with no commits has no branches and no default branch.
    if candidates.is_empty() {
        return Ok(result);
    }
    candidates.sort_by(|a, b| a.name.cmp(&b.name));

    let bases = bases(&repo, cli.base.as_deref(), base_remote)?;
    // `--switch` changes to a local base only. It does not make a branch.
    let switch_to = bases.iter().find(|b| b.local).map(|b| b.name.clone());
    // Do not report a base, or the remote copy of a local base.
    let skip: HashSet<String> = bases
        .iter()
        .flat_map(|b| {
            // The copy of a local base on the remote of `--remote`.
            let remote_copy = cli
                .remote
                .as_deref()
                .filter(|_| b.local)
                .map(|r| format!("{r}/{}", b.name));
            [Some(b.name.clone()), remote_copy]
        })
        .flatten()
        .collect();
    // A branch on the remote is compared with the remote copy of the base
    // only. The local base can have a merge that nobody pushed, and the remote
    // branch can then be the only published copy of the work.
    let remote_bases: Vec<Base> = bases.iter().filter(|b| !b.local).cloned().collect();
    let local_bases = drop_redundant_bases(&repo, bases)?;
    let mut checked_out = checked_out_branches(&repo)?;
    let head = head_branch(&repo)?;
    candidates.retain(|c| !skip.contains(&c.name));
    // The default branch is protected also when `--base` names another one.
    let protection = Protection::new(
        &cli.protect,
        &cli.unprotect,
        default_branch(&repo, base_remote).ok().flatten(),
    );
    candidates.retain(|c| {
        let name = match cli.remote.as_deref() {
            Some(remote) if c.remote => c.remote_name(remote),
            _ => &c.name,
        };
        !protection.protects(name)
    });

    let mut detector = Detector::new(repo.clone());
    let mut classified = Vec::with_capacity(candidates.len());
    let mut empty = Vec::with_capacity(candidates.len());
    // The tips of rebased and squashed branches, each with the base that
    // contains it. A merged branch is not necessary here: a branch below it
    // is also merged.
    // The upper branches of the local and of the remote branches are kept
    // apart, because they have different bases.
    let mut uppers = [Vec::new(), Vec::new()];
    for c in &candidates {
        let mut how = None;
        let mut same_tip = false;
        let bases = if c.remote {
            &remote_bases
        } else {
            &local_bases
        };
        for base in bases {
            how = detector.classify(c.tip, base.oid)?;
            if how.is_some() {
                same_tip = c.tip == base.oid;
                if how != Some(How::Merged) {
                    uppers[usize::from(c.remote)].push((c.tip, base.oid));
                }
                break;
            }
        }
        classified.push(how);
        empty.push(same_tip);
    }
    // A branch below a stale branch in a stack is also stale.
    for (c, how) in candidates.iter().zip(classified.iter_mut()) {
        if how.is_some() {
            continue;
        }
        for &(upper, base) in &uppers[usize::from(c.remote)] {
            if detector.stacked(c.tip, upper, base)? {
                *how = Some(How::Stacked);
                break;
            }
        }
    }

    if detector.walked() > GRAPH_HINT_COMMITS && !has_commit_graph(&repo) {
        result.hints.push(format!(
            "git-pare: {name}: checked {} commits without a commit-graph. \
             `git commit-graph write --reachable` makes git-pare faster.",
            detector.walked()
        ));
    }

    // If the branch of this worktree is stale, switch away from it before
    // the deletes, so that it can go with the other stale branches.
    let mut switch_refused = None;
    if cli.switch
        && let Some(head) = &head
        && candidates
            .iter()
            .zip(&classified)
            .any(|(c, how)| !c.remote && &c.name == head && how.is_some())
    {
        match switch_away(&repo, path, switch_to.as_deref()) {
            Ok(to) => {
                checked_out.remove(head);
                result.switched = Some(to);
            }
            Err(why) => switch_refused = Some(why),
        }
    }

    let mut to_delete_on_remote = Vec::new();
    for ((c, how), empty) in candidates.into_iter().zip(classified).zip(empty) {
        let Some(how) = how else { continue };
        // From here on, a failure must not hide what is already deleted: the
        // restore commit of each deleted branch is in the result.
        let time = match repo.find_commit(c.tip).map(|commit| commit.time()) {
            Ok(Ok(time)) => time.seconds,
            Ok(Err(e)) => {
                result
                    .errors
                    .push(format!("git-pare: {name}: {}: {e}", c.name));
                result.failed = true;
                continue;
            }
            Err(e) => {
                result
                    .errors
                    .push(format!("git-pare: {name}: {}: {e}", c.name));
                result.failed = true;
                continue;
            }
        };
        let found = Found {
            time,
            branch: c.name.clone(),
            how,
            empty,
        };
        if !cli.delete {
            result.found.push(found);
        } else if c.remote {
            if let Some(remote) = cli.remote.as_deref() {
                to_delete_on_remote.push((c.remote_name(remote).to_owned(), c.tip, found));
            }
        } else if checked_out.contains(&c.name) {
            let here = head.as_ref() == Some(&c.name);
            let why = if here { switch_refused.clone() } else { None };
            result.kept.push(Kept { found, why, here });
        } else {
            match delete_branch(&repo, &c.name, c.tip) {
                // The tip lets the user restore the branch:
                // git branch <name> <tip>
                Ok(()) => result.deleted.push(Deleted {
                    found,
                    tip: short_id(&repo, c.tip),
                }),
                Err(e) => {
                    result
                        .errors
                        .push(format!("git-pare: {name}: cannot delete {}: {e:#}", c.name));
                    result.failed = true;
                }
            }
        }
    }

    if !to_delete_on_remote.is_empty() {
        let refs: Vec<(String, ObjectId)> = to_delete_on_remote
            .iter()
            .map(|(b, tip, _)| (b.clone(), *tip))
            .collect();
        let remote = cli.remote.as_deref().unwrap_or(DEFAULT_REMOTE);
        let outcome = delete_on_remote(path, remote, &refs).unwrap_or_else(|e| {
            // The push did not start. Give the reason for each branch.
            let why = format!("{e:#}");
            refs.iter()
                .map(|(branch, _)| (branch.clone(), Err(why.clone())))
                .collect()
        });
        for (branch, tip, found) in to_delete_on_remote {
            match outcome.get(&branch) {
                Some(Ok(())) => result.deleted.push(Deleted {
                    found,
                    tip: short_id(&repo, tip),
                }),
                Some(Err(why)) => {
                    result.errors.push(format!(
                        "git-pare: {name}: {remote}/{branch} not deleted: {why}"
                    ));
                    result.failed = true;
                }
                None => {
                    result.errors.push(format!(
                        "git-pare: {name}: {remote}/{branch}: no result from git push"
                    ));
                    result.failed = true;
                }
            }
        }
    }
    Ok(result)
}

/// Deletes the local branch `name`, but only if it still has the commit `tip`
/// that the check found. If the branch moved in the meantime, it stays.
fn delete_branch(repo: &gix::Repository, name: &str, tip: ObjectId) -> Result<()> {
    use gix::refs::Target;
    use gix::refs::transaction::{PreviousValue, RefEdit};
    let full: gix::refs::FullName = format!("refs/heads/{name}").try_into()?;
    repo.edit_reference(RefEdit::delete(
        full,
        PreviousValue::MustExistAndMatch(Target::Object(tip)),
    ))?;
    Ok(())
}

/// An explanation for an error in a partial clone: such a repository does not
/// have all file contents, and git-pare reads them. git-pare does not delete anything
/// in a repository where the check failed.
fn partial_clone_note(path: &Path, cli: &Cli) -> &'static str {
    let partial = gix::open(path).is_ok_and(|repo| {
        let snapshot = repo.config_snapshot();
        [Some(cli.base_remote.as_str()), cli.remote.as_deref()]
            .into_iter()
            .flatten()
            .any(|r| {
                snapshot
                    .boolean(format!("remote.{r}.promisor").as_str())
                    .unwrap_or(false)
            })
    });
    if partial {
        " (this repository is a partial clone: git-pare cannot read file contents that git did not download)"
    } else {
        ""
    }
}

/// True unless the commit-graph file is not there. If git-pare cannot read the
/// file for a different reason, a new file does not help, so no hint.
fn has_commit_graph(repo: &gix::Repository) -> bool {
    match repo.commit_graph() {
        Ok(_) => true,
        Err(e) => !e.is_not_found(),
    }
}

/// The abbreviated id of a commit, as `git log --oneline` shows it: the length
/// follows `core.abbrev` and the size of the repository, and is long enough to
/// be unique. If gix cannot abbreviate the id, this gives 10 characters.
fn short_id(repo: &gix::Repository, id: ObjectId) -> String {
    use gix::prelude::ObjectIdExt;
    id.attach(repo)
        .shorten()
        .map_or_else(|_| id.to_string()[..10].to_owned(), |p| p.to_string())
}

/// Fetches from the remote with `git fetch`, so that the SSH and credential
/// configuration of the user apply. The fetch updates the remote-tracking refs
/// only. It does not prune them and it does not ask for a password, because
/// git-pare fetches many repositories in parallel.
fn fetch(path: &Path, remote: &str) -> std::result::Result<(), String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(path)
        // The settings `fetch.prune` and `fetch.recurseSubmodules` of the user
        // must not change what this fetch does.
        .args([
            "fetch",
            "--quiet",
            "--no-prune",
            "--no-recurse-submodules",
            remote,
        ])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

/// Deletes branches on the remote with one `git push`. The git CLI does the
/// push, so the user's SSH and credential configuration apply.
///
/// Each deletion has a lease on the tip from the last fetch. If the branch
/// on the remote has a different tip, the remote keeps it, because it can
/// hold commits that git-pare did not check.
///
/// Returns the result for each branch name.
fn delete_on_remote(
    path: &Path,
    remote: &str,
    branches: &[(String, ObjectId)],
) -> Result<HashMap<String, Result<(), String>>> {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(path)
        .args(["push", "--porcelain", remote]);
    for (branch, tip) in branches {
        cmd.arg(format!("--force-with-lease=refs/heads/{branch}:{tip}"));
    }
    for (branch, _) in branches {
        cmd.arg(format!(":refs/heads/{branch}"));
    }
    let out = cmd.output().context("cannot run git push")?;
    let stdout = String::from_utf8_lossy(&out.stdout);

    // Porcelain lines: <flag> TAB :<ref> TAB <summary>. The flag "-" is a
    // deleted ref; "!" is a rejected ref.
    let mut outcome = HashMap::new();
    for line in stdout.lines() {
        let mut fields = line.split('\t');
        let (Some(flag), Some(refspec), summary) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let Some(branch) = refspec.strip_prefix(":refs/heads/") else {
            continue;
        };
        let result = if flag == "-" {
            Ok(())
        } else {
            Err(summary.unwrap_or("rejected").to_owned())
        };
        outcome.insert(branch.to_owned(), result);
    }

    // If the push failed before it got to the refs (for example, no network),
    // give the git error for each branch.
    if !out.status.success() {
        let error = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        for (branch, _) in branches {
            outcome
                .entry(branch.clone())
                .or_insert_with(|| Err(error.clone()));
        }
    }
    Ok(outcome)
}

#[derive(Clone)]
struct Base {
    name: String,
    oid: ObjectId,
    /// True for a local branch, false for a remote-tracking ref.
    local: bool,
}

/// The branches to compare with. Without `--base`, these are the local
/// default branch and `<base remote>/<default>`. A branch counts as merged if
/// one of them contains it, because after a merge on the forge the local
/// default branch is often behind the remote.
fn bases(repo: &gix::Repository, explicit: Option<&str>, remote: &str) -> Result<Vec<Base>> {
    let find = |name: &str, local: bool| -> Result<Option<Base>> {
        let full = if local {
            format!("refs/heads/{name}")
        } else {
            format!("refs/remotes/{name}")
        };
        match repo.try_find_reference(full.as_str())? {
            Some(mut r) => Ok(Some(Base {
                name: name.to_owned(),
                oid: r.peel_to_id()?.detach(),
                local,
            })),
            None => Ok(None),
        }
    };

    if let Some(name) = explicit {
        // The local branch and its remote copy, as for the default branch.
        let both: Vec<Base> = [find(name, true)?, find(&format!("{remote}/{name}"), false)?]
            .into_iter()
            .flatten()
            .collect();
        if !both.is_empty() {
            return Ok(both);
        }
        return match find(name, false)? {
            Some(b) => Ok(vec![b]),
            None => bail!("no branch {name}"),
        };
    }

    let default =
        default_branch(repo, remote)?.context("cannot find the default branch; use --base")?;
    let bases: Vec<Base> = [
        find(&default, true)?,
        find(&format!("{remote}/{default}"), false)?,
    ]
    .into_iter()
    .flatten()
    .collect();
    if bases.is_empty() {
        bail!("no branch {default}");
    }
    Ok(bases)
}

/// If one base contains the other, keeps only the one that contains the
/// other, because each check against a base is slow on a long history. This
/// is the usual case: the local default branch is behind `<base remote>/<default>`.
fn drop_redundant_bases(repo: &gix::Repository, mut bases: Vec<Base>) -> Result<Vec<Base>> {
    if let [a, b] = &bases[..] {
        // x contains y if y is the merge base of the two.
        let merge_base = repo.merge_base(a.oid, b.oid)?.map(|id| id.detach());
        if merge_base == Some(b.oid) {
            bases.truncate(1);
        } else if merge_base == Some(a.oid) {
            bases.remove(0);
        }
    }
    Ok(bases)
}

/// The branch that `<remote>/HEAD` points to, or else the first local branch
/// of `main`, `master` and `trunk` that exists.
fn default_branch(repo: &gix::Repository, remote: &str) -> Result<Option<String>> {
    let prefix = format!("refs/remotes/{remote}/");
    if let Some(head) = repo.try_find_reference(format!("{prefix}HEAD").as_str())?
        && let gix::refs::TargetRef::Symbolic(target) = head.target()
        && let Some(name) = target
            .as_bstr()
            .to_str()
            .ok()
            .and_then(|t| t.strip_prefix(&prefix))
    {
        return Ok(Some(name.to_owned()));
    }
    for name in ["main", "master", "trunk"] {
        if repo
            .try_find_reference(format!("refs/heads/{name}").as_str())?
            .is_some()
        {
            return Ok(Some(name.to_owned()));
        }
    }
    Ok(None)
}

/// The branch that HEAD of the worktree at the path points to, or nothing
/// for a detached HEAD.
fn head_branch(repo: &gix::Repository) -> Result<Option<String>> {
    Ok(repo.head_name()?.and_then(|n| {
        n.as_bstr()
            .to_str()
            .ok()
            .and_then(|n| n.strip_prefix("refs/heads/"))
            .map(str::to_owned)
    }))
}

/// Switches the worktree at `path` to the branch `to`. Returns the branch,
/// or the reason why git-pare did not switch.
///
/// git-pare does not switch if a change is not committed, because `git switch`
/// moves such a change to the new branch without a message. Untracked files
/// do not stop the switch: `git switch` stops by itself if the switch would
/// overwrite one. The git CLI does the switch, so the checks and the hooks
/// of git apply.
fn switch_away(
    repo: &gix::Repository,
    path: &Path,
    to: Option<&str>,
) -> std::result::Result<String, String> {
    let to = to.ok_or("the base branch is not a local branch")?;
    if let Some(state) = repo.state() {
        use gix::state::InProgress::*;
        let what = match state {
            ApplyMailbox | ApplyMailboxRebase => "git am",
            Bisect => "a bisect",
            CherryPick | CherryPickSequence => "a cherry-pick",
            Merge => "a merge",
            Rebase | RebaseInteractive => "a rebase",
            Revert | RevertSequence => "a revert",
        };
        return Err(format!("{what} is in progress"));
    }
    let git = |args: &[&str]| -> std::result::Result<String, String> {
        let out = Command::new("git")
            .arg("-C")
            .arg(path)
            .args(args)
            .output()
            .map_err(|e| format!("cannot run git: {e}"))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
        }
    };
    if !git(&["status", "--porcelain", "--untracked-files=no"])?.is_empty() {
        return Err("changes are not committed".to_owned());
    }
    git(&["switch", "--quiet", to])?;
    Ok(to.to_owned())
}

/// Branches that HEAD of the main worktree or of a linked worktree points to,
/// and branches that a rebase or a bisect in a worktree works on. During a
/// rebase or a bisect, HEAD points to a commit, not to the branch.
fn checked_out_branches(repo: &gix::Repository) -> Result<HashSet<String>> {
    let mut names = HashSet::new();
    for wt in repo.worktrees_including_main()? {
        let wt = wt?;
        if let Some(head) = wt.head_name()?
            && let Some(name) = head
                .as_bstr()
                .to_str()
                .ok()
                .and_then(|n| n.strip_prefix("refs/heads/"))
        {
            names.insert(name.to_owned());
        }
        names.extend(branch_in_progress(wt.git_dir()));
    }
    Ok(names)
}

/// The branch that a rebase or a bisect in the worktree with this git
/// directory will return to. Git keeps its name in a file of the directory.
fn branch_in_progress(git_dir: &Path) -> Vec<String> {
    let read = |file: &str| std::fs::read_to_string(git_dir.join(file)).ok();
    let mut names = Vec::new();
    for file in ["rebase-merge/head-name", "rebase-apply/head-name"] {
        if let Some(head) = read(file)
            && let Some(name) = head.trim().strip_prefix("refs/heads/")
        {
            names.push(name.to_owned());
        }
    }
    // The file holds a branch name, or a commit if the bisect started on a
    // detached HEAD. A commit id is not the name of a branch that exists.
    if let Some(start) = read("BISECT_START") {
        names.push(start.trim().to_owned());
    }
    names
}

/// One branch on each line, with tabs between the fields: repository,
/// branch, result and age.
fn print_tsv(
    out: &mut impl Write,
    results: &[(PathBuf, RepoResult)],
    now: i64,
) -> std::io::Result<()> {
    for (path, r) in results {
        for f in &r.found {
            writeln!(
                out,
                "{}\t{}\t{}\t{}",
                path.display(),
                f.branch,
                f.how.as_str(),
                age(now - f.time)
            )?;
        }
    }
    Ok(())
}

fn age(secs: i64) -> String {
    let (n, unit) = match secs.max(0) {
        s if s < 3600 => (s / 60, "minute"),
        s if s < 86_400 => (s / 3600, "hour"),
        s if s < 14 * 86_400 => (s / 86_400, "day"),
        s if s < 60 * 86_400 => (s / (7 * 86_400), "week"),
        s if s < 365 * 86_400 => (s / (30 * 86_400), "month"),
        s => (s / (365 * 86_400), "year"),
    };
    let plural = if n == 1 { "" } else { "s" };
    format!("{n} {unit}{plural} ago")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
            .output()
            .expect("git runs");
        assert!(out.status.success(), "git {args:?} failed");
        String::from_utf8(out.stdout).unwrap()
    }

    #[test]
    fn delete_branch_keeps_a_branch_that_moved() {
        let dir = tempfile::TempDir::new().unwrap();
        let d = dir.path();
        git(d, &["init", "-q", "-b", "main"]);
        git(d, &["commit", "-q", "--allow-empty", "-m", "one"]);
        git(d, &["branch", "work"]);
        let checked: ObjectId = git(d, &["rev-parse", "work"]).trim().parse().unwrap();
        // The branch gets a commit after it was checked.
        git(d, &["switch", "-q", "work"]);
        git(d, &["commit", "-q", "--allow-empty", "-m", "two"]);
        git(d, &["switch", "-q", "main"]);

        let repo = gix::open(d).unwrap();
        assert!(delete_branch(&repo, "work", checked).is_err());
        assert!(git(d, &["branch", "--list", "work"]).contains("work"));

        let now: ObjectId = git(d, &["rev-parse", "work"]).trim().parse().unwrap();
        delete_branch(&repo, "work", now).unwrap();
        assert!(git(d, &["branch", "--list", "work"]).is_empty());
    }
}
