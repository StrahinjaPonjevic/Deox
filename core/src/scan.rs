use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, SystemTime};

use crate::listing::{read_folder, Entry};

/// Cooperative control of a running job, safe to share between threads. A job can be cancelled,
/// and a scan or duplicate search can also be paused and resumed.
#[derive(Default)]
pub struct Cancel {
    cancelled: AtomicBool,
    paused: AtomicBool,
}

impl Cancel {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    pub fn pause(&self) {
        self.paused.store(true, Ordering::Relaxed);
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::Relaxed);
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    /// Blocks the calling thread while the job is paused. Returns at once after a cancel.
    pub fn wait_while_paused(&self) {
        while self.is_paused() && !self.is_cancelled() {
            std::thread::sleep(PAUSE_CHECK);
        }
    }
}

/// How soon a paused thread notices that it may go on.
const PAUSE_CHECK: Duration = Duration::from_millis(50);

/// A folder in the index. A parent always comes before its subfolders.
pub struct DirEntry {
    /// `None` only for the scan root, which is the first entry.
    pub parent: Option<u32>,
    /// Empty for the scan root, whose path is [`Index::root`].
    pub name: Box<OsStr>,
    /// Set by [`Index::remove`]. The entry stays so that positions do not change.
    pub removed: bool,
}

pub struct FileEntry {
    /// Position of the containing folder in [`Index::dirs`].
    pub dir: u32,
    /// Not converted to text: a lossy name could point at a different file.
    pub name: Box<OsStr>,
    pub size: u64,
    pub modified: Option<SystemTime>,
    /// The contents are not on this disk (cloud storage), so nothing should read them.
    pub online_only: bool,
}

pub struct ScanError {
    pub path: Option<PathBuf>,
    pub message: String,
}

/// The scanned files. Folder paths are stored once, in a table, and files refer to them by position.
pub struct Index {
    pub root: PathBuf,
    pub dirs: Vec<DirEntry>,
    pub files: Vec<FileEntry>,
    pub errors: Vec<ScanError>,
    pub cancelled: bool,
    /// The folders that were read with everything below them: the root, unless only parts of it
    /// were scanned (see [`scan_parts`]).
    pub parts: Vec<PathBuf>,
}

impl Index {
    /// Full path of the folder at `id` in [`Index::dirs`].
    pub fn dir_path(&self, id: u32) -> PathBuf {
        let mut names = Vec::new();
        let mut dir = &self.dirs[id as usize];
        while let Some(parent) = dir.parent {
            names.push(Path::new(&dir.name));
            dir = &self.dirs[parent as usize];
        }
        let mut path = self.root.clone();
        path.extend(names.iter().rev());
        path
    }

    /// Full paths of all folders, in the order of [`Index::dirs`]. For passes over every file.
    pub fn dir_paths(&self) -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> = Vec::with_capacity(self.dirs.len());
        for dir in &self.dirs {
            let path = match dir.parent {
                Some(parent) => paths[parent as usize].join(&*dir.name),
                None => self.root.clone(),
            };
            paths.push(path);
        }
        paths
    }

    pub fn file_path(&self, file: &FileEntry) -> PathBuf {
        self.dir_path(file.dir).join(&*file.name)
    }

    /// Takes out what is gone from disk. Each path is a file, or a folder with everything in it.
    pub fn remove(&mut self, gone: &HashSet<&Path>) {
        let paths = self.dir_paths();
        // Parents come first, so a removed folder passes the mark down.
        for (id, path) in paths.iter().enumerate() {
            let inherited = self.dirs[id].parent.is_some_and(|parent| self.dirs[parent as usize].removed);
            if inherited || gone.contains(path.as_path()) {
                self.dirs[id].removed = true;
            }
        }
        // File paths are only built in folders that held something that is gone.
        let beside: HashSet<&Path> = gone.iter().filter_map(|path| path.parent()).collect();
        let dirs = &self.dirs;
        self.files.retain(|file| {
            let id = file.dir as usize;
            let folder = paths[id].as_path();
            !dirs[id].removed && !(beside.contains(folder) && gone.contains(folder.join(&*file.name).as_path()))
        });
    }

    /// For each folder in [`Index::dirs`], whether it, or any folder above it, has a name starting
    /// with a dot. Tools keep their own data there: it is measured like everything else, but
    /// offered for removal only where a rule names it.
    pub fn in_dot_folder(&self) -> Vec<bool> {
        let mut inside: Vec<bool> = Vec::with_capacity(self.dirs.len());
        for dir in &self.dirs {
            inside.push(match dir.parent {
                Some(parent) => inside[parent as usize] || is_dot_name(&dir.name),
                // The folders above the root count too, so the answer for a file does not
                // depend on where the scan started.
                None => self.root.components().any(|c| matches!(c, Component::Normal(name) if is_dot_name(name))),
            });
        }
        inside
    }
}

pub(crate) fn is_dot_name(name: &OsStr) -> bool {
    name.as_encoded_bytes().starts_with(b".")
}

/// Builds an [`Index`] from full paths.
pub struct IndexBuilder {
    index: Index,
    ids: HashMap<PathBuf, u32>,
}

impl IndexBuilder {
    pub fn new(root: impl Into<PathBuf>) -> IndexBuilder {
        let root = root.into();
        let ids = HashMap::from([(root.clone(), 0)]);
        let dirs = vec![DirEntry { parent: None, name: OsStr::new("").into(), removed: false }];
        let parts = vec![root.clone()];
        let index = Index { root, dirs, files: Vec::new(), errors: Vec::new(), cancelled: false, parts };
        IndexBuilder { index, ids }
    }

    /// The position of the folder at `path`, adding it and any missing parents.
    ///
    /// # Panics
    /// If `path` is not the root or below it.
    pub fn dir(&mut self, path: &Path) -> u32 {
        if let Some(&id) = self.ids.get(path) {
            return id;
        }
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
            panic!("{} is outside the index root", path.display());
        };
        let parent = Some(self.dir(parent));
        let id = u32::try_from(self.index.dirs.len()).expect("too many folders");
        self.index.dirs.push(DirEntry { parent, name: name.into(), removed: false });
        self.ids.insert(path.to_path_buf(), id);
        id
    }

    /// Adds the file at `path`, which must be below the root.
    pub fn file(&mut self, path: &Path, size: u64, modified: Option<SystemTime>) {
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
            panic!("{} is not a file path", path.display());
        };
        let dir = self.dir(parent);
        self.index.files.push(FileEntry { dir, name: name.into(), size, modified, online_only: false });
    }

    pub fn finish(mut self) -> Index {
        self.index.files.shrink_to_fit();
        self.index.dirs.shrink_to_fit();
        self.index
    }
}

/// Walks `root` in parallel and indexes every regular file.
/// Links and junctions are not entered. Unreadable entries are recorded in
/// `Index::errors` and never abort the scan.
/// `progress` receives the number of files indexed so far, their total size in bytes, and the path
/// and size of the file just indexed, once per file.
pub fn scan(root: &Path, cancel: &Cancel, progress: impl FnMut(u64, u64, &Path, u64)) -> Index {
    scan_with_folders(root, cancel, progress, |_| {})
}

/// Like [`scan`], and also calls `on_folder` with every folder the walk enters.
///
/// Every folder is entered, protected ones too: they take space like any other. What may be
/// removed is decided afterwards, by the rules and by [`crate::protect`].
///
/// Folders are read in parallel, so their order differs between runs. The callbacks run on the
/// calling thread.
pub fn scan_with_folders(
    root: &Path,
    cancel: &Cancel,
    progress: impl FnMut(u64, u64, &Path, u64),
    on_folder: impl FnMut(&Path),
) -> Index {
    scan_parts(root, &[root.to_path_buf()], cancel, progress, on_folder)
}

/// Like [`scan_with_folders`], but reads only `folders` and what lies below them. The folders on
/// the way down from `root` appear in the index without their own files.
///
/// # Panics
/// If a folder is not `root` or below it. The folders must not lie inside one another.
pub fn scan_parts(
    root: &Path,
    folders: &[PathBuf],
    cancel: &Cancel,
    mut progress: impl FnMut(u64, u64, &Path, u64),
    mut on_folder: impl FnMut(&Path),
) -> Index {
    let mut builder = IndexBuilder::new(root);
    builder.index.parts = folders.to_vec();
    // A link given as a starting folder is not followed either.
    let starts: Vec<&PathBuf> =
        folders.iter().filter(|f| !std::fs::symlink_metadata(f).is_ok_and(|m| m.is_symlink())).collect();
    let mut bytes = 0u64;
    let (sender, listings) = mpsc::channel();
    std::thread::scope(|threads| {
        threads.spawn(move || {
            rayon::scope(|pool| {
                for start in starts {
                    let sender = sender.clone();
                    pool.spawn(move |pool| read_tree(pool, start.clone(), cancel, sender));
                }
            })
        });
        // Only this thread touches the index; the workers just read folders.
        for listing in listings {
            cancel.wait_while_paused();
            if cancel.is_cancelled() {
                break;
            }
            // Already known from its parent's listing, which always arrives first, unless the scan
            // starts at this folder.
            let dir = builder.dir(&listing.path);
            on_folder(&listing.path);
            for folder in &listing.folders {
                builder.dir(folder);
            }
            if let Some(e) = listing.error {
                builder.index.errors.push(ScanError { path: Some(listing.path.clone()), message: e.to_string() });
            }
            for file in listing.files {
                cancel.wait_while_paused();
                if cancel.is_cancelled() {
                    break;
                }
                let path = listing.path.join(&file.name);
                let name = file.name.into_boxed_os_str();
                let Entry { size, modified, online_only, .. } = file;
                builder.index.files.push(FileEntry { dir, name, size, modified, online_only });
                bytes += size;
                progress(builder.index.files.len() as u64, bytes, &path, size);
            }
        }
    });
    builder.index.cancelled = cancel.is_cancelled();
    builder.finish()
}

/// What one folder holds, as read by a worker.
struct Listing {
    path: PathBuf,
    files: Vec<Entry>,
    /// Subfolders, which will be read too.
    folders: Vec<PathBuf>,
    error: Option<io::Error>,
}

/// Reads `path` and queues its subfolders on the pool.
fn read_tree<'s>(pool: &rayon::Scope<'s>, path: PathBuf, cancel: &'s Cancel, sender: Sender<Listing>) {
    cancel.wait_while_paused();
    if cancel.is_cancelled() {
        return;
    }
    let (mut files, mut folders) = (Vec::new(), Vec::new());
    let error = read_folder(&path, cancel, |entry| {
        if entry.is_dir {
            folders.push(path.join(&entry.name));
        } else {
            files.push(entry);
        }
    })
    .err();
    let subfolders = folders.clone();
    // Sent before the subfolders are queued, so a parent always arrives before its children.
    if sender.send(Listing { path, files, folders, error }).is_err() {
        return;
    }
    for folder in subfolders {
        let sender = sender.clone();
        pool.spawn(move |pool| read_tree(pool, folder, cancel, sender));
    }
}
