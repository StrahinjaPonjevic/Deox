//! Empty folders and empty files. They free no space, but clutter folders and searches.
//!
//! Programs often keep an empty folder or file on purpose (a place to write to, a marker), so
//! everything here needs a look first, and places that belong to programs are left out.

use crate::protect::{key_of, ScanGuard};
use crate::report::{Category, Confidence, Finding};
use crate::scan::{is_dot_name, Index};
use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Folders of package managers, where an empty entry is part of an install.
const PACKAGE_FOLDERS: [&str; 2] = ["node_modules", "site-packages"];

/// Empty files that Python needs: they make a folder a package or mark it as typed.
const MARKER_FILES: [&str; 2] = ["__init__.py", "py.typed"];

/// Finds the empty folders and files in a whole scan, leaving out what `findings` lists already.
pub fn find_empty(index: &Index, findings: &[Finding]) -> Vec<Finding> {
    let users = env::var_os("USERPROFILE").and_then(|profile| Some(PathBuf::from(profile).parent()?.to_path_buf()));
    find_empty_in(index, findings, users.as_deref())
}

/// [`find_empty`] with the folder that holds the user profiles (`C:\Users`) given.
pub fn find_empty_in(index: &Index, findings: &[Finding], users: Option<&Path>) -> Vec<Finding> {
    if index.cancelled {
        return Vec::new();
    }
    let dirs = index.dir_paths();
    let guard = ScanGuard::new(&index.root);
    let users = users.map(key_of);
    let in_dot_folder = index.in_dot_folder();
    let listed: HashSet<&Path> = findings.iter().map(|f| f.path.as_path()).collect();
    let offered = |path: &Path| {
        !listed.contains(path) && in_place_of_its_own(path, users.as_deref()) && !guard.protects(path)
    };

    // A folder that could not be read may hold anything.
    let unread: HashSet<&Path> = index.errors.iter().filter_map(|e| e.path.as_deref()).collect();
    // A folder that something listed lies in is not offered as a whole either.
    let around: HashSet<&Path> = findings.iter().flat_map(|f| f.path.ancestors().skip(1)).collect();
    let mut holds: Vec<bool> =
        dirs.iter().map(|path| unread.contains(path.as_path()) || around.contains(path.as_path())).collect();
    for file in &index.files {
        holds[file.dir as usize] = true;
    }
    // Parents come before their subfolders, so walking backwards carries it all the way up.
    for (id, dir) in index.dirs.iter().enumerate().rev() {
        if let Some(parent) = dir.parent {
            holds[parent as usize] |= holds[id];
        }
    }

    let mut found = Vec::new();
    // Whether the folder, or one above it, is listed already: only the outermost one is offered.
    let mut taken = vec![false; dirs.len()];
    for (id, dir) in index.dirs.iter().enumerate() {
        let path = &dirs[id];
        let Some(parent) = dir.parent else { continue };
        taken[id] = taken[parent as usize] || listed.contains(path.as_path());
        if taken[id] || holds[id] || dir.removed || in_dot_folder[id] || !offered(path) || !holds_nothing(path) {
            continue;
        }
        taken[id] = true;
        found.push(finding(
            path.clone(),
            None,
            Category::EmptyFolder,
            "Empty folders",
            "Holds no files, at most other empty folders. Some programs expect a folder to be there, so check where it is first.",
        ));
    }

    for file in &index.files {
        let id = file.dir as usize;
        if file.size > 0 || file.online_only || taken[id] || in_dot_folder[id] || is_dot_name(&file.name) {
            continue;
        }
        if MARKER_FILES.iter().any(|name| file.name.eq_ignore_ascii_case(name)) {
            continue;
        }
        let path = dirs[id].join(&*file.name);
        if offered(&path) {
            found.push(finding(
                path,
                file.modified,
                Category::EmptyFile,
                "Empty files",
                "Holds no data. Some programs use an empty file as a marker, so check where it is first.",
            ));
        }
    }
    found
}

/// Leaves out what lies directly on a drive or in a user profile, where Windows and programs keep
/// their own (an empty `Music` folder), what lies in `AppData`, and the folders of package managers.
fn in_place_of_its_own(path: &Path, users: Option<&[String]>) -> bool {
    let key = key_of(path);
    // `[prefix, root, name]`: directly on a drive or share.
    if key.len() <= 3 {
        return false;
    }
    if let Some(below) = users.and_then(|users| key.strip_prefix(users)) {
        // `[profile, name]`, or `[profile, "appdata", ..]`.
        if below.len() <= 2 || below[1] == "appdata" {
            return false;
        }
    }
    !key.iter().any(|name| PACKAGE_FOLDERS.contains(&name.as_str()))
}

/// Whether `dir` holds nothing but folders that hold nothing, as it is on disk now. The scan does
/// not record links and junctions, so a folder with only those in it looked empty.
fn holds_nothing(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|mut entries| {
        entries.all(|entry| {
            entry.is_ok_and(|entry| {
                entry.file_type().is_ok_and(|kind| kind.is_dir() && !kind.is_symlink()) && holds_nothing(&entry.path())
            })
        })
    })
}

fn finding(path: PathBuf, modified: Option<SystemTime>, category: Category, rule: &str, reason: &str) -> Finding {
    Finding {
        path,
        size: 0,
        modified,
        category,
        confidence: Confidence::Review,
        rule: rule.to_string(),
        reason: reason.to_string(),
        uninstall: None,
        kept: None,
    }
}
