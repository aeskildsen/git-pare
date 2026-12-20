//! Find out if a branch is already in a base branch.
//!
//! The check has three levels, from the strongest proof to the weakest:
//!
//! 1. `merged`: the branch tip is an ancestor of the base.
//! 2. `rebased`: each commit on the branch has a commit with the same change-hash
//!    on the base. Rebase merges and cherry-picks give this result.
//! 3. `squashed`: the full diff of the branch, from the merge base to the tip,
//!    has the same change-hash as one commit on the base. Squash merges give this
//!    result.
//! 4. `stacked`: the branch is part of a branch that has one of the results
//!    above. Its tip is an ancestor of the tip of that upper branch, and the
//!    upper branch keeps a change in each file that the branch changes. A
//!    stack of pull requests, where only the top one was squash-merged, gives
//!    this result.
//!
//! A change-hash is a hash of a diff that ignores line numbers, so the same
//! change gives the same hash after it moves to a different parent. It does not
//! ignore whitespace, because whitespace has a meaning in some files (YAML,
//! Python, Makefiles), and it includes the file mode.
//! The check can miss a branch (for example, when a merge needed a conflict
//! fix), but it does not report a branch whose change is not on the base.
//!
//! This module uses gitoxide. gitoxide has no `git patch-id`, so the module
//! calculates its own hash (see [`Detector::diff_change_hash`]). The hashes
//! do not agree with git, but they agree with each other, and git-pare only
//! compares them with each other.

use anyhow::Result;
use gix::ObjectId;
use gix::diff::blob::{Algorithm, Diff, InternedInput, sources::byte_lines};
use gix::diff::tree::{Recorder, State, recorder::Change};
use gix::objs::TreeRefIter;
use gix::objs::tree::EntryKind;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    Merged,
    Rebased,
    Squashed,
    Stacked,
}

impl How {
    pub fn as_str(self) -> &'static str {
        match self {
            How::Merged => "merged",
            How::Rebased => "rebased",
            How::Squashed => "squashed",
            How::Stacked => "stacked",
        }
    }
}

/// A change-hash: a 128-bit hash of a diff.
type ChangeHash = u128;

/// A files-key: a 64-bit hash of the paths of a diff and the kind of the
/// entry on each side. Two diffs with the same change-hash have the same
/// files-key, because a change-hash includes the same data. So a commit with a
/// different files-key cannot match, and git-pare does not compare its file
/// contents. `git cherry` uses the same method with its header-only patch-id.
/// Two different diffs can have the same files-key. Then git-pare compares
/// their change-hashes, so this is slower but not wrong.
type FilesKey = u64;

/// Below this number of commits, one thread calculates the files-keys faster
/// than a group of threads.
const PARALLEL_MIN: usize = 256;

/// The object cache of each thread that calculates files-keys.
const THREAD_CACHE: usize = 4 * 1024 * 1024;

/// Lines of context before and after each hunk that go into a change-hash, as
/// in a unified diff. Without context, two small changes in different places
/// of a file could get the same hash. A hunk in a repeated place gets more
/// context (see [`context_for`]).
const CONTEXT: u32 = 3;

/// Wider context for a hunk whose place is not clear with [`CONTEXT`] lines.
const WIDER_CONTEXT: [u32; 4] = [6, 12, 24, 48];

/// git treats a file as binary if its first 8000 bytes contain a NUL byte.
const BINARY_PROBE: usize = 8000;

/// One side of a changed file: the object and the kind of the tree entry
/// (regular file, executable file, symbolic link or submodule).
#[derive(Clone, Copy, PartialEq, Eq)]
struct Side {
    oid: ObjectId,
    kind: EntryKind,
}

/// One changed file: its path and the entry on each side. `None` is a side
/// where the file does not exist (or is a directory).
struct FileChange {
    path: Vec<u8>,
    old: Option<Side>,
    new: Option<Side>,
}

/// Classifies branches of one repository. It keeps the changed files and the
/// change-hash of each commit, because many branches share the same range of
/// base commits.
pub struct Detector {
    repo: gix::Repository,
    /// The same repository, for the threads that calculate files-keys.
    shared: gix::ThreadSafeRepository,
    state: State,
    change_hashes: HashMap<ObjectId, Option<ChangeHash>>,
    /// The files-key of each commit. A merge commit has `None`.
    keys: HashMap<ObjectId, Option<FilesKey>>,
    /// For each rebased or squashed tip and its base: the commits of the
    /// branch, from the merge base to the tip.
    stale_ranges: HashMap<(ObjectId, ObjectId), HashSet<ObjectId>>,
    /// The number of commits that the ranges walked. A commit-graph makes
    /// each step of the walk faster.
    walked: usize,
}

impl Detector {
    pub fn new(mut repo: gix::Repository) -> Self {
        // A cache for commits and trees helps the merge-base search and the
        // many tree diffs. The gitoxide documentation recommends one for
        // repeated merge-base calls.
        repo.object_cache_size_if_unset(64 * 1024 * 1024);
        Self {
            shared: repo.clone().into_sync(),
            repo,
            state: State::default(),
            change_hashes: HashMap::new(),
            keys: HashMap::new(),
            stale_ranges: HashMap::new(),
            walked: 0,
        }
    }

    /// Returns how `tip` got into `base`, or `None` if its change is not there.
    pub fn classify(&mut self, tip: ObjectId, base: ObjectId) -> Result<Option<How>> {
        let Some(merge_base) = self.repo.merge_base(tip, base)? else {
            // The histories are not related.
            return Ok(None);
        };
        let merge_base = merge_base.detach();
        if merge_base == tip {
            return Ok(Some(How::Merged));
        }

        let branch_commits = self.range(merge_base, tip)?;
        let net = self.tree_diff(Some(self.tree_of(merge_base)?), self.tree_of(tip)?)?;
        let net_id = self.diff_change_hash(&net)?;

        // Calculate the change-hash (which compares file contents) only for
        // base commits whose files-key can match. This is much faster on a
        // long history. A rebased commit has the files-key of one branch
        // commit. A squash commit has the files-key of the net diff of the
        // branch.
        let mut keys = HashSet::new();
        if net_id.is_some() {
            keys.insert(files_key(&net));
        }
        self.fill_keys(&branch_commits)?;
        let mut can_be_rebased = true;
        let mut branch_keys = HashSet::new();
        for oid in &branch_commits {
            match self.keys[oid] {
                Some(key) => {
                    branch_keys.insert(key);
                }
                None => can_be_rebased = false,
            }
        }
        if can_be_rebased {
            keys.extend(branch_keys);
        }

        let base_commits = self.range(merge_base, base)?;
        self.fill_keys(&base_commits)?;
        let mut on_base = HashSet::new();
        for oid in base_commits {
            if let Some(key) = self.keys[&oid]
                && keys.contains(&key)
                && let Some(id) = self.commit_change_hash(oid)?
            {
                on_base.insert(id);
            }
        }
        if on_base.is_empty() {
            return Ok(None);
        }

        if can_be_rebased {
            let mut all_found = true;
            for oid in &branch_commits {
                match self.commit_change_hash(*oid)? {
                    Some(id) if on_base.contains(&id) => {}
                    _ => {
                        all_found = false;
                        break;
                    }
                }
            }
            if all_found {
                self.keep_range(tip, base, branch_commits);
                return Ok(Some(How::Rebased));
            }
        }

        if let Some(id) = net_id
            && on_base.contains(&id)
        {
            self.keep_range(tip, base, branch_commits);
            return Ok(Some(How::Squashed));
        }
        Ok(None)
    }

    /// Returns true if the branch at `tip` is a lower part of the branch at
    /// `upper`, and `upper` is in `base` (merged, rebased or squashed).
    ///
    /// `upper` must be a tip that [`Detector::classify`] found rebased or
    /// squashed against `base`. `tip` must be a branch that `classify` did
    /// not find. `tip` must be an ancestor of `upper`, so each commit of the
    /// branch is also a commit of the upper branch. The upper branch must also
    /// keep the change of the branch in each file, compared with their merge
    /// base with `base`. Without this condition, a later commit of the upper
    /// branch can remove or replace the change of the branch, and the change
    /// is then not in `base`. For a text file, the later commits must not
    /// touch a line that the branch adds, and must not touch the place where
    /// the branch removes lines. For any other file, the file must be the same
    /// in both branches. When the check is not sure, the answer is no.
    pub fn stacked(&mut self, tip: ObjectId, upper: ObjectId, base: ObjectId) -> Result<bool> {
        if tip == upper {
            return Ok(false);
        }
        // A branch that is not merged is an ancestor of `upper` only if its
        // tip is one of the commits of the upper branch. This lookup is much
        // faster than a merge-base search on a long history.
        let in_upper = self
            .stale_ranges
            .get(&(upper, base))
            .is_some_and(|commits| commits.contains(&tip));
        if !in_upper {
            return Ok(false);
        }
        let Some(lower) = self.net_changes(tip, base)? else {
            return Ok(false);
        };
        let Some(upper) = self.net_changes(upper, base)? else {
            return Ok(false);
        };
        if lower.is_empty() {
            return Ok(false);
        }
        for change in &lower {
            let Some(later) = upper.iter().find(|c| c.path == change.path) else {
                return Ok(false);
            };
            if !self.kept(change, later)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// True if the change of a lower branch to one file is still in the file
    /// of the upper branch, which contains the lower branch.
    fn kept(&self, lower: &FileChange, upper: &FileChange) -> Result<bool> {
        if lower.new == upper.new {
            return Ok(true);
        }
        // The file is different in the upper branch. Only the lines of a
        // regular text file can tell if the change is still there.
        let (Some(lower_new), Some(upper_new)) = (lower.new, upper.new) else {
            return Ok(false);
        };
        let regular = |kind| matches!(kind, EntryKind::Blob | EntryKind::BlobExecutable);
        if lower_new.kind != upper_new.kind || !regular(lower_new.kind) {
            return Ok(false);
        }
        let (Blob::Text(before), Blob::Text(lower_text), Blob::Text(upper_text)) = (
            self.blob(lower.old)?,
            self.blob(lower.new)?,
            self.blob(upper.new)?,
        ) else {
            return Ok(false);
        };
        let made = hunks(&before, &lower_text);
        let later = hunks(&lower_text, &upper_text);
        // Both lists use the lines of the lower file: `made` by its `after`
        // range, `later` by its `before` range.
        Ok(made.iter().all(|(_, mine)| {
            later.iter().all(|(theirs, _)| {
                if mine.is_empty() {
                    // The lower branch removed lines here. A later change at
                    // the same place can put them back.
                    !(theirs.start <= mine.start && mine.start <= theirs.end)
                } else {
                    // A later change that removes or replaces a line of the
                    // lower branch. An insertion between two lines keeps them.
                    theirs.is_empty() || theirs.end <= mine.start || mine.end <= theirs.start
                }
            })
        }))
    }

    fn keep_range(&mut self, tip: ObjectId, base: ObjectId, commits: Vec<ObjectId>) {
        self.stale_ranges
            .insert((tip, base), commits.into_iter().collect());
    }

    /// The files that the branch at `tip` changes, compared with its merge
    /// base with `base`. `None` if the histories are not related.
    fn net_changes(&mut self, tip: ObjectId, base: ObjectId) -> Result<Option<Vec<FileChange>>> {
        let Some(merge_base) = self.repo.merge_base(tip, base)? else {
            return Ok(None);
        };
        let old = self.tree_of(merge_base.detach())?;
        let new = self.tree_of(tip)?;
        Ok(Some(self.tree_diff(Some(old), new)?))
    }

    /// The number of commits that the checks walked.
    pub fn walked(&self) -> usize {
        self.walked
    }

    /// Commits that `to` can reach and `from` cannot.
    fn range(&mut self, from: ObjectId, to: ObjectId) -> Result<Vec<ObjectId>> {
        let walk = self.repo.rev_walk([to]).with_hidden([from]).all()?;
        let mut out = Vec::new();
        for info in walk {
            out.push(info?.id);
        }
        self.walked += out.len();
        Ok(out)
    }

    fn tree_of(&self, commit: ObjectId) -> Result<ObjectId> {
        tree_of(&self.repo, commit)
    }

    fn tree_diff(&mut self, old: Option<ObjectId>, new: ObjectId) -> Result<Vec<FileChange>> {
        tree_diff(&self.repo, &mut self.state, old, new)
    }

    fn commit_diff(&mut self, oid: ObjectId) -> Result<Option<Vec<FileChange>>> {
        commit_diff(&self.repo, &mut self.state, oid)
    }

    /// Calculates the files-key of each commit in `commits` that does not
    /// have one yet. Many commits are divided between threads. Each thread
    /// gets an adjacent part of the walk, because adjacent commits share
    /// trees in the object cache.
    fn fill_keys(&mut self, commits: &[ObjectId]) -> Result<()> {
        let todo: Vec<ObjectId> = commits
            .iter()
            .filter(|oid| !self.keys.contains_key(*oid))
            .copied()
            .collect();
        if todo.len() < PARALLEL_MIN {
            for oid in todo {
                let key = commit_diff(&self.repo, &mut self.state, oid)?.map(|d| files_key(&d));
                self.keys.insert(oid, key);
            }
            return Ok(());
        }
        let size = todo.len().div_ceil(rayon::current_num_threads() * 2);
        let shared = &self.shared;
        let parts = todo
            .par_chunks(size)
            .map(|part| {
                let mut repo = shared.to_thread_local();
                repo.object_cache_size_if_unset(THREAD_CACHE);
                let mut state = State::default();
                part.iter()
                    .map(|&oid| {
                        let key = commit_diff(&repo, &mut state, oid)?.map(|d| files_key(&d));
                        Ok((oid, key))
                    })
                    .collect::<Result<Vec<_>>>()
            })
            .collect::<Result<Vec<_>>>()?;
        for part in parts {
            self.keys.extend(part);
        }
        Ok(())
    }

    /// The change-hash of one commit against its parent. A merge commit or an
    /// empty commit has no change-hash.
    fn commit_change_hash(&mut self, oid: ObjectId) -> Result<Option<ChangeHash>> {
        if let Some(id) = self.change_hashes.get(&oid) {
            return Ok(*id);
        }
        let id = match self.commit_diff(oid)? {
            Some(diff) => self.diff_change_hash(&diff)?,
            None => None,
        };
        self.change_hashes.insert(oid, id);
        Ok(id)
    }

    /// A hash of the changes in `diff`. For each file, it hashes the path and
    /// the kind of the entry on each side (so a change of the executable bit
    /// counts), then for each hunk of a line diff the removed lines, the added
    /// lines and up to three lines of context on each side. It ignores line
    /// numbers only. For a binary file or a submodule, it hashes the two
    /// object ids.
    ///
    /// An empty diff matches every other empty diff, so it proves nothing and
    /// gives `None`. A diff with a change in a place that the file repeats gives
    /// `None` too (see `ChangeHasher::text_diff`).
    fn diff_change_hash(&self, diff: &[FileChange]) -> Result<Option<ChangeHash>> {
        if diff.is_empty() {
            return Ok(None);
        }
        let mut h = ChangeHasher::new();
        for change in diff {
            h.bytes(b"file", &change.path);
            let kind = |side: Option<Side>| side.map_or(0, |s| s.kind as u16).to_le_bytes();
            h.bytes(b"mode", &[kind(change.old), kind(change.new)].concat());
            let old = self.blob(change.old)?;
            let new = self.blob(change.new)?;
            match (old, new) {
                (Blob::Text(old), Blob::Text(new)) => {
                    if !h.text_diff(&old, &new) {
                        return Ok(None);
                    }
                }
                (old, new) => {
                    h.bytes(b"old", old.opaque_id());
                    h.bytes(b"new", new.opaque_id());
                }
            }
        }
        Ok(Some(h.finish()))
    }

    fn blob(&self, side: Option<Side>) -> Result<Blob> {
        match side {
            None => Ok(Blob::Text(Vec::new())),
            Some(Side {
                oid,
                kind: EntryKind::Commit,
            }) => Ok(Blob::Opaque(oid)),
            Some(Side { oid, .. }) => {
                let data = self.repo.find_blob(oid)?.detach().data;
                let probe = &data[..data.len().min(BINARY_PROBE)];
                if probe.contains(&0) {
                    Ok(Blob::Opaque(oid))
                } else {
                    Ok(Blob::Text(data))
                }
            }
        }
    }
}

fn tree_of(repo: &gix::Repository, commit: ObjectId) -> Result<ObjectId> {
    Ok(repo.find_commit(commit)?.tree_id()?.detach())
}

/// The tree of the single parent of a commit: `Some(None)` for a root
/// commit, `None` for a merge commit.
fn parent_tree(repo: &gix::Repository, commit: ObjectId) -> Result<Option<Option<ObjectId>>> {
    let c = repo.find_commit(commit)?;
    let parents: Vec<ObjectId> = c.parent_ids().map(|id| id.detach()).collect();
    match parents[..] {
        [] => Ok(Some(None)),
        [p] => Ok(Some(Some(tree_of(repo, p)?))),
        _ => Ok(None),
    }
}

/// The diff of a commit against its parent, or `None` for a merge commit.
fn commit_diff(
    repo: &gix::Repository,
    state: &mut State,
    oid: ObjectId,
) -> Result<Option<Vec<FileChange>>> {
    let Some(parent) = parent_tree(repo, oid)? else {
        return Ok(None);
    };
    let tree = tree_of(repo, oid)?;
    Ok(Some(tree_diff(repo, state, parent, tree)?))
}

/// The changed files between two trees, sorted by path. `None` is the empty
/// tree. It does not detect renames, so a rename is a deletion and an
/// addition.
fn tree_diff(
    repo: &gix::Repository,
    state: &mut State,
    old: Option<ObjectId>,
    new: ObjectId,
) -> Result<Vec<FileChange>> {
    let kind = repo.object_hash();
    let old_data = match old {
        Some(id) => repo.find_tree(id)?.detach().data,
        None => Vec::new(),
    };
    let new_data = repo.find_tree(new)?.detach().data;
    let mut recorder = Recorder::default();
    gix::diff::tree(
        TreeRefIter::from_bytes(&old_data, kind),
        TreeRefIter::from_bytes(&new_data, kind),
        state,
        &repo.objects,
        &mut recorder,
    )?;

    // A directory entry is not a file. Its files come as separate changes.
    let side = |mode: gix::objs::tree::EntryMode, oid: ObjectId| {
        (!mode.is_tree()).then_some(Side {
            oid,
            kind: mode.kind(),
        })
    };
    let mut out = Vec::new();
    for change in recorder.records {
        let (path, old, new) = match change {
            Change::Addition {
                entry_mode,
                oid,
                path,
                ..
            } => (path, None, side(entry_mode, oid)),
            Change::Deletion {
                entry_mode,
                oid,
                path,
                ..
            } => (path, side(entry_mode, oid), None),
            Change::Modification {
                previous_entry_mode,
                previous_oid,
                entry_mode,
                oid,
                path,
            } => (
                path,
                side(previous_entry_mode, previous_oid),
                side(entry_mode, oid),
            ),
        };
        if old.is_some() || new.is_some() {
            out.push(FileChange {
                path: path.into(),
                old,
                new,
            });
        }
    }
    // The diff visits the trees breadth first; sort so that the same
    // changes always give the same change-hash.
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/// The files-key of a diff that [`tree_diff`] sorted by path.
fn files_key(diff: &[FileChange]) -> FilesKey {
    let mut h = DefaultHasher::new();
    let kind = |side: Option<Side>| side.map_or(0, |s| s.kind as u16);
    for change in diff {
        change.path.hash(&mut h);
        kind(change.old).hash(&mut h);
        kind(change.new).hash(&mut h);
    }
    h.finish()
}

/// The hunks of a line diff, as the line ranges on the old and the new side.
fn hunks(old: &[u8], new: &[u8]) -> Vec<(Range<u32>, Range<u32>)> {
    let input = InternedInput::new(byte_lines(old), byte_lines(new));
    Diff::compute(Algorithm::Histogram, &input)
        .hunks()
        .map(|h| (h.before, h.after))
        .collect()
}

/// The number of context lines to hash around a hunk. It is [`CONTEXT`] if
/// the removed lines and that context occur once in the old file. If they
/// occur more than once (a snapshot file or a run of closing braces), the same
/// change in another place would have the same change-hash. Then the context
/// grows, step by step, until the place is clear. `None` if it is not clear
/// with the widest context. A hunk at the start or at the end of the file has
/// fewer context lines, and its place is clear.
fn context_for<T: PartialEq>(old: &[T], hunk: &Range<u32>) -> Option<u32> {
    let (start, end) = (hunk.start as usize, hunk.end as usize);
    for context in std::iter::once(CONTEXT).chain(WIDER_CONTEXT) {
        let lines = context as usize;
        if start < lines || end + lines > old.len() {
            return Some(context);
        }
        let window = &old[start - lines..end + lines];
        let mut found = 0;
        for part in old.windows(window.len()) {
            if part == window {
                found += 1;
                if found > 1 {
                    break;
                }
            }
        }
        if found <= 1 {
            return Some(context);
        }
    }
    None
}

/// One side of a file change, ready to hash.
enum Blob {
    Text(Vec<u8>),
    /// A binary file or a submodule commit: only its id is hashed.
    Opaque(ObjectId),
}

impl Blob {
    fn opaque_id(&self) -> &[u8] {
        match self {
            Blob::Opaque(oid) => oid.as_bytes(),
            Blob::Text(data) if data.is_empty() => b"",
            // A text side next to a binary side: the content identifies it.
            Blob::Text(data) => data,
        }
    }
}

/// Two 64-bit hashers with different start states, together a 128-bit hash.
/// The standard hasher is not stable between Rust versions, but git-pare only
/// compares hashes from the same run.
struct ChangeHasher(DefaultHasher, DefaultHasher);

impl ChangeHasher {
    fn new() -> Self {
        let a = DefaultHasher::new();
        let mut b = DefaultHasher::new();
        b.write_u8(0xa5);
        Self(a, b)
    }

    /// Hashes a tag and a byte string. The length prefix keeps the parts
    /// separate, so "ab"+"c" and "a"+"bc" give different hashes.
    fn bytes(&mut self, tag: &[u8], data: &[u8]) {
        for h in [&mut self.0, &mut self.1] {
            tag.hash(h);
            data.hash(h);
        }
    }

    /// Hashes a line as it is. Whitespace and line endings count: the same
    /// words with different indentation are a different change.
    fn line(&mut self, tag: &[u8], line: &[u8]) {
        self.bytes(tag, line);
    }

    /// Hashes the line diff of two versions of a file. Returns false if the
    /// place of a change is not clear: the lines around it occur more than
    /// once in the old file. The same change in another place of that file
    /// would then give the same hash, so the diff must not get a change-hash.
    fn text_diff(&mut self, old: &[u8], new: &[u8]) -> bool {
        let input = InternedInput::new(byte_lines(old), byte_lines(new));
        let diff = Diff::compute(Algorithm::Histogram, &input);
        let old_lines = &input.before;
        let new_lines = &input.after;
        for hunk in diff.hunks() {
            let Some(context) = context_for(old_lines, &hunk.before) else {
                return false;
            };
            let before = hunk.before.start.saturating_sub(context)..hunk.before.start;
            let after = hunk.before.end..(hunk.before.end + context).min(old_lines.len() as u32);
            self.bytes(b"hunk", b"");
            for i in before {
                self.line(b" ", input.interner[old_lines[i as usize]]);
            }
            for i in hunk.before.clone() {
                self.line(b"-", input.interner[old_lines[i as usize]]);
            }
            for i in hunk.after.clone() {
                self.line(b"+", input.interner[new_lines[i as usize]]);
            }
            for i in after {
                self.line(b" ", input.interner[old_lines[i as usize]]);
            }
        }
        true
    }

    fn finish(&self) -> ChangeHash {
        (u128::from(self.0.finish()) << 64) | u128::from(self.1.finish())
    }
}
