//! Find out if a branch is already in a base branch.
//!
//! The check has three levels, from the strongest proof to the weakest:
//!
//! 1. `merged`: the branch tip is an ancestor of the base.
//! 2. `rebased`: each commit on the branch has a commit with the same patch-id
//!    on the base. Rebase merges and cherry-picks give this result.
//! 3. `squashed`: the full diff of the branch, from the merge base to the tip,
//!    has the same patch-id as one commit on the base. Squash merges give this
//!    result.
//! 4. `stacked`: the branch is part of a branch that has one of the results
//!    above. Its tip is an ancestor of the tip of that upper branch, and the
//!    upper branch keeps a change in each file that the branch changes. A
//!    stack of pull requests, where only the top one was squash-merged, gives
//!    this result.
//!
//! A patch-id is a hash of a diff that ignores line numbers, so the same
//! change gives the same id after it moves to a different parent. It does not
//! ignore whitespace, because whitespace has a meaning in some files (YAML,
//! Python, Makefiles), and it includes the file mode.
//! The check can miss a branch (for example, when a merge needed a conflict
//! fix), but it does not report a branch whose change is not on the base.
//!
//! This module uses gitoxide. gitoxide has no `git patch-id`, so the module
//! calculates its own id (see [`Detector::diff_patch_id`]). The ids do not
//! agree with git, but they agree with each other, and git-pare only compares
//! them with each other.

use anyhow::Result;
use gix::ObjectId;
use gix::diff::blob::{Algorithm, Diff, InternedInput, sources::byte_lines};
use gix::diff::tree::{Recorder, State, recorder::Change};
use gix::objs::TreeRefIter;
use gix::objs::tree::EntryKind;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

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

/// A patch-id: a 128-bit hash of a diff.
type PatchId = u128;

/// Changed file names of one commit, compared with its parent.
type Paths = Rc<BTreeSet<Vec<u8>>>;

/// Lines of context before and after each hunk that go into a patch-id, as
/// in a unified diff. Without context, two small changes in different places
/// of a file could get the same id. A hunk in a repeated place gets more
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
/// patch-id of each commit, because many branches share the same range of
/// base commits.
pub struct Detector {
    repo: gix::Repository,
    state: State,
    patch_ids: HashMap<ObjectId, Option<PatchId>>,
    paths: HashMap<ObjectId, Option<Paths>>,
    /// For each rebased or squashed tip and its base: the commits of the
    /// branch, from the merge base to the tip.
    stale_ranges: HashMap<(ObjectId, ObjectId), HashSet<ObjectId>>,
    /// The number of commits that the ranges walked. A commit-graph makes
    /// each step of the walk faster.
    walked: usize,
    /// For each base commit: the parents of every commit that it can reach.
    /// One walk of the base history gives this. It makes the merge-base
    /// search and the ranges cheap on a repository without a commit-graph.
    histories: HashMap<ObjectId, Rc<History>>,
}

/// The parents of each commit in the history of a base commit.
struct History {
    parents: HashMap<ObjectId, Vec<ObjectId>>,
    /// The commits in the order of the walk, newest first. A diff of a commit
    /// finds the trees of its neighbours in the object cache, so the order
    /// matters for the speed.
    order: Vec<ObjectId>,
}

/// Where a branch leaves the base history.
struct Fork {
    merge_base: ObjectId,
    /// The commits of the branch that are not in the base history, or `None`
    /// if the merge-base search did not find them.
    branch: Option<Vec<ObjectId>>,
}

impl Detector {
    pub fn new(mut repo: gix::Repository) -> Self {
        // A cache for commits and trees helps the merge-base search and the
        // many tree diffs. The gitoxide documentation recommends one for
        // repeated merge-base calls.
        repo.object_cache_size_if_unset(64 * 1024 * 1024);
        Self {
            repo,
            state: State::default(),
            patch_ids: HashMap::new(),
            paths: HashMap::new(),
            stale_ranges: HashMap::new(),
            walked: 0,
            histories: HashMap::new(),
        }
    }

    /// Returns how `tip` got into `base`, or `None` if its change is not there.
    pub fn classify(&mut self, tip: ObjectId, base: ObjectId) -> Result<Option<How>> {
        let Some(fork) = self.fork(tip, base)? else {
            // The histories are not related.
            return Ok(None);
        };
        let merge_base = fork.merge_base;
        if merge_base == tip {
            return Ok(Some(How::Merged));
        }

        let branch_commits = match fork.branch {
            Some(commits) => {
                self.walked += commits.len();
                commits
            }
            None => self.range(merge_base, tip)?,
        };
        let net = self.tree_diff(Some(self.tree_of(merge_base)?), self.tree_of(tip)?)?;
        let net_paths: BTreeSet<Vec<u8>> = net.iter().map(|c| c.path.clone()).collect();
        let net_id = self.diff_patch_id(&net)?;

        // Two diffs with the same patch-id change the same files. So compute
        // the patch-id (which compares file contents) only for base commits
        // whose file names can match. This is much faster on a long history.
        // A rebased commit changes a subset of the files that the branch
        // commits change; a squash commit changes the same files as the net
        // diff of the branch.
        let mut branch_paths = BTreeSet::new();
        let mut can_be_rebased = true;
        for oid in &branch_commits {
            match self.commit_paths(*oid)? {
                Some(p) => branch_paths.extend(p.iter().cloned()),
                None => can_be_rebased = false,
            }
        }

        let mut on_base = HashSet::new();
        for oid in self.base_range(merge_base, base)? {
            let Some(paths) = self.commit_paths(oid)? else {
                continue;
            };
            let rebase_match = can_be_rebased && paths.is_subset(&branch_paths);
            let squash_match = *paths == net_paths;
            if (rebase_match || squash_match)
                && let Some(id) = self.commit_patch_id(oid)?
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
                match self.commit_patch_id(*oid)? {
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
        let Some(fork) = self.fork(tip, base)? else {
            return Ok(None);
        };
        let old = self.tree_of(fork.merge_base)?;
        let new = self.tree_of(tip)?;
        Ok(Some(self.tree_diff(Some(old), new)?))
    }

    /// The number of commits that the checks walked.
    pub fn walked(&self) -> usize {
        self.walked
    }

    /// The parents of all commits that `base` can reach. One walk builds it
    /// for each base commit.
    fn history(&mut self, base: ObjectId) -> Result<Rc<History>> {
        if let Some(h) = self.histories.get(&base) {
            return Ok(h.clone());
        }
        let mut history = History {
            parents: HashMap::new(),
            order: Vec::new(),
        };
        for info in self.repo.rev_walk([base]).all()? {
            let info = info?;
            history.order.push(info.id);
            history
                .parents
                .insert(info.id, info.parent_ids.iter().copied().collect());
        }
        let history = Rc::new(history);
        self.histories.insert(base, history.clone());
        Ok(history)
    }

    /// Where the branch at `tip` leaves the history of `base`, or `None` if
    /// the histories are not related.
    ///
    /// A walk from `tip` stops at the first commits that `base` can reach.
    /// Every common ancestor is an ancestor of one of these commits. So if
    /// there is only one, it is the merge base, and the commits that the walk
    /// passed are the commits of the branch. With more than one, or if the
    /// walk fails, the merge-base search of gitoxide gives the answer.
    fn fork(&mut self, tip: ObjectId, base: ObjectId) -> Result<Option<Fork>> {
        if let Ok(Some(fork)) = self.fork_in_history(tip, base) {
            return Ok(Some(fork));
        }
        Ok(self.repo.merge_base(tip, base)?.map(|id| Fork {
            merge_base: id.detach(),
            branch: None,
        }))
    }

    fn fork_in_history(&mut self, tip: ObjectId, base: ObjectId) -> Result<Option<Fork>> {
        let history = self.history(base)?;
        let mut leaves = HashSet::new();
        let mut branch = Vec::new();
        let mut seen = HashSet::new();
        let mut todo = vec![tip];
        while let Some(id) = todo.pop() {
            if !seen.insert(id) {
                continue;
            }
            if history.parents.contains_key(&id) {
                leaves.insert(id);
                continue;
            }
            branch.push(id);
            todo.extend(self.repo.find_commit(id)?.parent_ids().map(|p| p.detach()));
        }
        let mut leaves = leaves.into_iter();
        match (leaves.next(), leaves.next()) {
            (Some(merge_base), None) => Ok(Some(Fork {
                merge_base,
                branch: Some(branch),
            })),
            _ => Ok(None),
        }
    }

    /// Commits that `base` can reach and `merge_base` cannot.
    fn base_range(&mut self, merge_base: ObjectId, base: ObjectId) -> Result<Vec<ObjectId>> {
        let history = self.history(base)?;
        if !history.parents.contains_key(&merge_base) {
            return self.range(merge_base, base);
        }
        let mut below = HashSet::new();
        let mut todo = vec![merge_base];
        while let Some(id) = todo.pop() {
            if below.insert(id) {
                todo.extend(history.parents[&id].iter().copied());
            }
        }
        let out: Vec<ObjectId> = history
            .order
            .iter()
            .filter(|id| !below.contains(*id))
            .copied()
            .collect();
        self.walked += out.len();
        Ok(out)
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
        Ok(self.repo.find_commit(commit)?.tree_id()?.detach())
    }

    /// The single parent of a commit: `Some(None)` for a root commit, `None`
    /// for a merge commit.
    fn parent_tree(&self, commit: ObjectId) -> Result<Option<Option<ObjectId>>> {
        let c = self.repo.find_commit(commit)?;
        let parents: Vec<ObjectId> = c.parent_ids().map(|id| id.detach()).collect();
        match parents[..] {
            [] => Ok(Some(None)),
            [p] => Ok(Some(Some(self.tree_of(p)?))),
            _ => Ok(None),
        }
    }

    /// The changed files between two trees. `None` is the empty tree. It does
    /// not detect renames, so a rename is a deletion and an addition.
    fn tree_diff(&mut self, old: Option<ObjectId>, new: ObjectId) -> Result<Vec<FileChange>> {
        let kind = self.repo.object_hash();
        let old_data = match old {
            Some(id) => self.repo.find_tree(id)?.detach().data,
            None => Vec::new(),
        };
        let new_data = self.repo.find_tree(new)?.detach().data;
        let mut recorder = Recorder::default();
        gix::diff::tree(
            TreeRefIter::from_bytes(&old_data, kind),
            TreeRefIter::from_bytes(&new_data, kind),
            &mut self.state,
            &self.repo.objects,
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
        // changes always give the same patch-id.
        out.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(out)
    }

    /// The diff of a commit against its parent, or `None` for a merge commit.
    fn commit_diff(&mut self, oid: ObjectId) -> Result<Option<Vec<FileChange>>> {
        let Some(parent) = self.parent_tree(oid)? else {
            return Ok(None);
        };
        let tree = self.tree_of(oid)?;
        Ok(Some(self.tree_diff(parent, tree)?))
    }

    /// The files that a commit changes, compared with its parent. A merge
    /// commit gives `None`.
    fn commit_paths(&mut self, oid: ObjectId) -> Result<Option<Paths>> {
        if let Some(p) = self.paths.get(&oid) {
            return Ok(p.clone());
        }
        let p = self
            .commit_diff(oid)?
            .map(|diff| Rc::new(diff.into_iter().map(|c| c.path).collect()));
        self.paths.insert(oid, p.clone());
        Ok(p)
    }

    /// The patch-id of one commit against its parent. A merge commit or an
    /// empty commit has no patch-id.
    fn commit_patch_id(&mut self, oid: ObjectId) -> Result<Option<PatchId>> {
        if let Some(id) = self.patch_ids.get(&oid) {
            return Ok(*id);
        }
        let id = match self.commit_diff(oid)? {
            Some(diff) => self.diff_patch_id(&diff)?,
            None => None,
        };
        self.patch_ids.insert(oid, id);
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
    /// `None` too (see `PatchHasher::text_diff`).
    fn diff_patch_id(&self, diff: &[FileChange]) -> Result<Option<PatchId>> {
        if diff.is_empty() {
            return Ok(None);
        }
        let mut h = PatchHasher::new();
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
/// change in another place would have the same patch-id. Then the context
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
/// compares ids from the same run.
struct PatchHasher(DefaultHasher, DefaultHasher);

impl PatchHasher {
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
    /// would then give the same hash, so the diff must not get a patch-id.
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

    fn finish(&self) -> PatchId {
        (u128::from(self.0.finish()) << 64) | u128::from(self.1.finish())
    }
}
