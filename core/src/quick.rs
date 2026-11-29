//! The places a quick scan reads: where temporary files, caches and downloads collect.
//!
//! A cleanup rule for a place outside these folders finds nothing in a quick scan until the place
//! is added here.

use crate::protect::resolve;
use directories::UserDirs;
use std::env;
use std::path::PathBuf;

/// Applications under `%APPDATA%` whose caches the rules name.
const ROAMING_CACHES: [&str; 5] = ["Discord", "Slack", "Spotify", r"Microsoft\Teams", "Code"];

/// Folders of one drive that a quick scan reads.
pub struct Area {
    /// The drive, which holds all of `folders`.
    pub root: PathBuf,
    /// None of these lies inside another.
    pub folders: Vec<PathBuf>,
}

/// The folders of a quick scan that exist on this computer, grouped by drive.
pub fn quick_areas() -> Vec<Area> {
    let var = |name: &str, below: &str| env::var_os(name).map(|value| PathBuf::from(value).join(below));
    let mut folders: Vec<PathBuf> = [
        var("TEMP", ""),
        var("LOCALAPPDATA", ""),
        var("SystemRoot", "Temp"),
        var("SystemRoot", r"SoftwareDistribution\Download"),
        var("SystemRoot", r"SoftwareDistribution\DeliveryOptimization"),
        var("USERPROFILE", r".cargo\registry\cache"),
        var("USERPROFILE", r".gradle\caches"),
        UserDirs::new().and_then(|dirs| dirs.download_dir().map(PathBuf::from)),
    ]
    .into_iter()
    .flatten()
    .collect();
    for app in ROAMING_CACHES {
        for cache in ["Cache", "Code Cache", "GPUCache"] {
            folders.extend(var("APPDATA", app).map(|app| app.join(cache)));
        }
    }
    areas(folders)
}

/// Groups the folders that exist by drive, in their real spelling, leaving out any that lies
/// inside another.
pub fn areas(folders: Vec<PathBuf>) -> Vec<Area> {
    let mut real: Vec<PathBuf> = folders.iter().filter(|f| f.is_dir()).map(|f| resolve(f)).collect();
    // A folder sorts before everything inside it.
    real.sort();
    let mut areas: Vec<Area> = Vec::new();
    for folder in real {
        if areas.iter().any(|area| area.folders.iter().any(|kept| folder.starts_with(kept))) {
            continue;
        }
        let Some(drive) = folder.ancestors().last().map(PathBuf::from) else { continue };
        match areas.iter_mut().find(|area| area.root == drive) {
            Some(area) => area.folders.push(folder),
            None => areas.push(Area { root: drive, folders: vec![folder] }),
        }
    }
    areas
}
