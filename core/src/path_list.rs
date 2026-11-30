//! Lists of paths the user keeps, each in a text file with one path per line: the ignored paths
//! and the reference folders.

use crate::lines;
use crate::protect::key_of;
use crate::report::Finding;
use anyhow::{bail, Context, Result};
use directories::ProjectDirs;
use std::path::{Path, PathBuf};

/// `%LOCALAPPDATA%\Deox\data\ignored.txt`, beside the action log.
pub fn default_ignore_path() -> Option<PathBuf> {
    data_file("ignored.txt")
}

/// `%LOCALAPPDATA%\Deox\data\reference-folders.txt`, beside the action log.
pub fn default_reference_path() -> Option<PathBuf> {
    data_file("reference-folders.txt")
}

fn data_file(name: &str) -> Option<PathBuf> {
    ProjectDirs::from("", "", "Deox").map(|d| d.data_local_dir().join(name))
}

#[derive(Default)]
pub struct PathList(Vec<PathBuf>);

impl PathList {
    /// The list in `file`; empty if there is no such file yet. A file that cannot be read is an
    /// error, so that it is never mistaken for an empty list and overwritten.
    pub fn load(file: &Path) -> Result<PathList> {
        let entries = lines::read(file).with_context(|| format!("cannot read the list of paths in {}", file.display()))?;
        Ok(PathList(entries.into_iter().map(PathBuf::from).collect()))
    }

    /// Replaces `file` with this list; a failure leaves the old one.
    pub fn save(&self, file: &Path) -> Result<()> {
        let entries = self.0.iter().map(|path| path.display().to_string());
        lines::write(file, entries).with_context(|| format!("cannot save the list of paths to {}", file.display()))
    }

    pub fn add(&mut self, path: &Path) -> Result<()> {
        // A name that is not valid text would be saved as a different one and not be recognized.
        if path.to_str().is_none_or(str::is_empty) {
            bail!("{} cannot be written to the list", path.display());
        }
        let key = key_of(path);
        if !self.0.iter().any(|known| key_of(known) == key) {
            self.0.push(path.to_path_buf());
        }
        Ok(())
    }

    pub fn remove(&mut self, path: &Path) {
        self.0.retain(|known| known != path);
    }

    pub fn paths(&self) -> &[PathBuf] {
        &self.0
    }

    /// A check of whether a path is a listed one or lies below it, made to be asked about many
    /// paths. Letter case does not matter, as on Windows.
    pub fn covering(&self) -> impl Fn(&Path) -> bool {
        let listed: Vec<_> = self.0.iter().map(|path| key_of(path)).collect();
        move |path| {
            let key = key_of(path);
            listed.iter().any(|l| key.starts_with(l))
        }
    }

    /// Leaves out the findings at or below a listed path, and those of a folder that holds one:
    /// moving that folder would take the listed path along. Findings without a path, such as
    /// installed programs, stay.
    pub fn filter(&self, findings: &mut Vec<Finding>) {
        if self.0.is_empty() {
            return;
        }
        let listed: Vec<_> = self.0.iter().map(|path| key_of(path)).collect();
        findings.retain(|finding| {
            let key = key_of(&finding.path);
            key.is_empty() || !listed.iter().any(|l| key.starts_with(l) || l.starts_with(&key))
        });
    }
}
