use crate::path_list::PathList;
use crate::protect::{is_system_dir, ScanGuard};
use crate::report::{Category, Confidence, Finding, KeptCopy};
use crate::scan::{is_dot_name, Cancel, FileEntry, Index, ScanError};
use blake3::{Hash, Hasher};
use rayon::prelude::*;
use same_file::Handle;
use std::cmp::Ordering as CmpOrdering;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::SystemTime;

/// Bytes hashed before committing to a full read of a file.
const PARTIAL_BYTES: u64 = 64 * 1024;

/// Files with identical content that are distinct on disk (hard links count once).
pub struct DupeGroup {
    pub size: u64,
    /// The first entry is the copy that is kept; only the others are ever offered.
    pub files: Vec<DupeFile>,
}

/// A copy as it was when scanned; deletion re-checks it against the disk.
pub struct DupeFile {
    pub path: PathBuf,
    pub modified: Option<SystemTime>,
    /// Never offered for deletion.
    pub protected: bool,
}

#[derive(Default)]
pub struct Duplicates {
    pub groups: Vec<DupeGroup>,
    pub errors: Vec<ScanError>,
    pub cancelled: bool,
}

/// Finds files with identical content: by size, then a hash of the first 64 KiB,
/// then a hash of the whole file. Files smaller than `min_size` bytes and empty files
/// are ignored. `progress(stage, done, total)` is called from worker threads.
pub fn find_duplicates(
    index: &Index,
    cancel: &Cancel,
    min_size: u64,
    progress: &(dyn Fn(&str, u64, u64) + Sync),
) -> Duplicates {
    let errors = Mutex::new(Vec::new());

    let mut by_size: HashMap<u64, Vec<&FileEntry>> = HashMap::new();
    // Copies a tool keeps under dot names (`.git`, editor extensions) are not spare copies, and
    // neither are the ones Windows and programs keep in their own folders. A file that is only in
    // cloud storage would be downloaded by reading it.
    let in_dot_folder = index.in_dot_folder();
    let in_system_folder = in_system_folder(index);
    let comparable = |f: &&FileEntry| {
        let folder = f.dir as usize;
        f.size > 0
            && f.size >= min_size
            && !f.online_only
            && !in_dot_folder[folder]
            && !in_system_folder[folder]
            && !is_dot_name(&f.name)
    };
    for file in index.files.iter().filter(comparable) {
        by_size.entry(file.size).or_default().push(file);
    }
    let candidates: Vec<&FileEntry> = by_size.into_values().filter(|g| g.len() > 1).flatten().collect();

    let partial = hash_groups(index, candidates, Some(PARTIAL_BYTES),cancel, &errors, &Stage::new("Comparing file beginnings", progress));
    // Hard links share their content, so they are collapsed before the costly full read.
    let stage = Stage::new("Checking for hard links", progress);
    stage.total.store(partial.iter().map(|g| g.len() as u64).sum(), Ordering::Relaxed);
    let distinct: Vec<&FileEntry> =
        partial.into_par_iter().flat_map_iter(|g| distinct_on_disk(index, g, cancel, &errors, &stage)).collect();
    let full = hash_groups(index, distinct, None,cancel, &errors, &Stage::new("Comparing whole files", progress));

    let errors = errors.into_inner().unwrap_or_default();
    if cancel.is_cancelled() {
        return Duplicates { groups: Vec::new(), errors, cancelled: true };
    }
    let guard = ScanGuard::new(&index.root);
    let groups = full.into_iter().map(|g| group(index, &guard, g)).collect();
    Duplicates { groups, errors, cancelled: false }
}

/// For each folder in the index, whether it, or a folder between it and the scan root, belongs to
/// Windows or to programs (see [`is_system_dir`]).
fn in_system_folder(index: &Index) -> Vec<bool> {
    let paths = index.dir_paths();
    let mut inside = vec![false; paths.len()];
    for (id, dir) in index.dirs.iter().enumerate() {
        inside[id] = dir.parent.is_some_and(|parent| inside[parent as usize]) || is_system_dir(&paths[id]);
    }
    inside
}

/// Progress of one phase, reported every few hundred files.
struct Stage<'a> {
    label: &'static str,
    total: AtomicU64,
    done: AtomicU64,
    report: &'a (dyn Fn(&str, u64, u64) + Sync),
}

impl<'a> Stage<'a> {
    fn new(label: &'static str, report: &'a (dyn Fn(&str, u64, u64) + Sync)) -> Self {
        Stage { label, total: AtomicU64::new(0), done: AtomicU64::new(0), report }
    }

    fn tick(&self) {
        let done = self.done.fetch_add(1, Ordering::Relaxed) + 1;
        let total = self.total.load(Ordering::Relaxed);
        if done.is_multiple_of(256) || done == total {
            (self.report)(self.label, done, total);
        }
    }
}

impl DupeGroup {
    /// Every copy except the kept one that may be deleted. Protected paths are left out.
    pub fn findings(&self) -> Vec<Finding> {
        let first = &self.files[0];
        let kept = KeptCopy { path: first.path.clone(), modified: first.modified, protected: first.protected };
        self.files[1..]
            .iter()
            .filter(|f| !f.protected)
            .map(|f| spare_copy(self.size, f.path.clone(), f.modified, &kept))
            .collect()
    }
}

/// The suggestion to remove a copy while `kept` stays.
fn spare_copy(size: u64, path: PathBuf, modified: Option<SystemTime>, kept: &KeptCopy) -> Finding {
    Finding {
        path,
        size,
        modified,
        category: Category::Duplicate,
        confidence: Confidence::Review,
        rule: "Duplicate files".to_string(),
        reason: format!("Identical content to {}", kept.path.display()),
        uninstall: None,
        kept: Some(kept.clone()),
    }
}

/// A choice of the copy to keep, made for every group at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    Oldest,
    Newest,
    ShortestPath,
}

impl Keep {
    /// `Less` when the first copy suits this choice better than the second.
    fn compare(self, a: (&Path, Option<SystemTime>), b: (&Path, Option<SystemTime>)) -> CmpOrdering {
        match self {
            Keep::Oldest => a.1.cmp(&b.1),
            Keep::Newest => b.1.cmp(&a.1),
            Keep::ShortestPath => a.0.as_os_str().len().cmp(&b.0.as_os_str().len()),
        }
    }
}

/// Keeps the spare copy at `path` instead of the one its group keeps now. Like the other choices
/// of what to keep, it returns each pair that changed places: the copy kept now and the one that
/// is spare now.
pub fn keep_this(findings: &mut Vec<Finding>, path: &Path) -> Vec<(PathBuf, PathBuf)> {
    let chosen = findings
        .iter()
        .filter(|f| f.path == path)
        .find_map(|f| Some((f.kept.as_ref()?.path.clone(), f.path.clone())));
    switch_kept(findings, &chosen.into_iter().collect())
}

/// In every group, keeps the copy that suits `keep` best. A protected copy stays the kept one, and
/// so does the present one among equals.
pub fn keep_by(findings: &mut Vec<Finding>, keep: Keep) -> Vec<(PathBuf, PathBuf)> {
    // By the path a group keeps now, the spare copy that beats it and every other.
    let mut better: HashMap<&Path, &Finding> = HashMap::new();
    for finding in findings.iter() {
        let Some(kept) = finding.kept.as_ref().filter(|kept| !kept.protected) else { continue };
        let best = better.get(kept.path.as_path()).map_or((kept.path.as_path(), kept.modified), |f| (&f.path, f.modified));
        if keep.compare((&finding.path, finding.modified), best).is_lt() {
            better.insert(&kept.path, finding);
        }
    }
    let chosen = better.into_iter().map(|(kept, f)| (kept.to_path_buf(), f.path.clone())).collect();
    switch_kept(findings, &chosen)
}

/// Treats the folders in `references` as holding the originals: a group with a copy there keeps
/// one of those, and nothing there is suggested, as a duplicate or as anything else.
pub fn keep_references(findings: &mut Vec<Finding>, references: &PathList) -> Vec<(PathBuf, PathBuf)> {
    if references.paths().is_empty() {
        return Vec::new();
    }
    let covered = references.covering();
    let mut chosen = HashMap::new();
    for finding in findings.iter() {
        let Some(kept) = &finding.kept else { continue };
        if !covered(&kept.path) && covered(&finding.path) {
            chosen.entry(kept.path.clone()).or_insert_with(|| finding.path.clone());
        }
    }
    let swaps = switch_kept(findings, &chosen);
    // A copy kept in a reference folder stays the kept one, whatever is chosen later.
    for kept in findings.iter_mut().filter_map(|f| f.kept.as_mut()) {
        kept.protected |= covered(&kept.path);
    }
    references.filter(findings);
    swaps
}

/// `chosen` names, by the path a group keeps now, the spare copy to keep instead. The copy kept
/// so far takes that one's place among the spare copies, unless it is protected.
fn switch_kept(findings: &mut Vec<Finding>, chosen: &HashMap<PathBuf, PathBuf>) -> Vec<(PathBuf, PathBuf)> {
    // What each of those groups keeps from now on.
    let new: HashMap<PathBuf, KeptCopy> = findings
        .iter()
        .filter_map(|f| {
            let old = &f.kept.as_ref()?.path;
            (chosen.get(old)? == &f.path)
                .then(|| (old.clone(), KeptCopy { path: f.path.clone(), modified: f.modified, protected: false }))
        })
        .collect();
    let mut swaps = Vec::new();
    findings.retain_mut(|finding| {
        let Some(old) = finding.kept.clone() else { return true };
        let Some(kept) = new.get(&old.path) else { return true };
        let promoted = finding.path == kept.path;
        if promoted && old.protected {
            return false;
        }
        let (path, modified) = if promoted {
            swaps.push((kept.path.clone(), old.path.clone()));
            (old.path, old.modified)
        } else {
            (finding.path.clone(), finding.modified)
        };
        *finding = spare_copy(finding.size, path, modified, kept);
        true
    });
    // As in `add_duplicates`, a spare copy is listed only as a duplicate.
    let spare: HashSet<&Path> = swaps.iter().map(|(_, spare)| spare.as_path()).collect();
    findings.retain(|f| f.category != Category::OldLarge || !spare.contains(f.path.as_path()));
    swaps
}

/// Orders a group so the copy to keep comes first: a protected copy (it can never be
/// deleted anyway), otherwise the oldest.
fn group(index: &Index, guard: &ScanGuard, files: Vec<&FileEntry>) -> DupeGroup {
    let size = files[0].size;
    let mut files: Vec<DupeFile> = files
        .into_iter()
        .map(|f| {
            let path = index.file_path(f);
            DupeFile { protected: guard.protects(&path), path, modified: f.modified }
        })
        .collect();
    files.sort_by_cached_key(|f| (!f.protected, f.modified, f.path.clone()));
    DupeGroup { size, files }
}

/// Hashes files in parallel and keeps only the groups that still hold two or more.
fn hash_groups<'a>(
    index: &Index,
    files: Vec<&'a FileEntry>,
    limit: Option<u64>,
    cancel: &Cancel,
    errors: &Mutex<Vec<ScanError>>,
    stage: &Stage,
) -> Vec<Vec<&'a FileEntry>> {
    stage.total.store(files.len() as u64, Ordering::Relaxed);
    let hashed: Vec<((u64, Hash), &FileEntry)> = files
        .into_par_iter()
        .filter_map(|file| {
            cancel.wait_while_paused();
            if cancel.is_cancelled() {
                return None;
            }
            let path = index.file_path(file);
            let result = hash_file(&path, limit, cancel);
            stage.tick();
            match result {
                Ok(hash) => Some(((file.size, hash), file)),
                Err(e) => {
                    record(errors, &path, &e);
                    None
                }
            }
        })
        .collect();
    let mut groups: HashMap<(u64, Hash), Vec<&FileEntry>> = HashMap::new();
    for (key, file) in hashed {
        groups.entry(key).or_default().push(file);
    }
    groups.into_values().filter(|g| g.len() > 1).collect()
}

/// Drops files that are the same on-disk file as one already seen (hard links).
/// Returns nothing if fewer than two distinct files remain.
fn distinct_on_disk<'a>(
    index: &Index,
    files: Vec<&'a FileEntry>,
    cancel: &Cancel,
    errors: &Mutex<Vec<ScanError>>,
    stage: &Stage,
) -> Vec<&'a FileEntry> {
    let mut seen = HashSet::new();
    let distinct: Vec<&FileEntry> = files
        .into_iter()
        .filter(|file| {
            stage.tick();
            cancel.wait_while_paused();
            if cancel.is_cancelled() {
                return false;
            }
            let path = index.file_path(file);
            match Handle::from_path(&path) {
                Ok(handle) => seen.insert(handle),
                Err(e) => {
                    record(errors, &path, &e);
                    false
                }
            }
        })
        .collect();
    if distinct.len() > 1 {
        distinct
    } else {
        Vec::new()
    }
}

/// Holds each read back while the job is paused, so that a large file does not run on.
struct Pausable<'a>(File, &'a Cancel);

impl Read for Pausable<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.1.wait_while_paused();
        self.0.read(buffer)
    }
}

fn hash_file(path: &Path, limit: Option<u64>, cancel: &Cancel) -> io::Result<Hash> {
    let file = Pausable(File::open(path)?, cancel);
    let mut hasher = Hasher::new();
    match limit {
        Some(n) => hasher.update_reader(file.take(n))?,
        None => hasher.update_reader(file)?,
    };
    Ok(hasher.finalize())
}

fn record(errors: &Mutex<Vec<ScanError>>, path: &Path, e: &io::Error) {
    if let Ok(mut list) = errors.lock() {
        list.push(ScanError { path: Some(path.to_path_buf()), message: e.to_string() });
    }
}
