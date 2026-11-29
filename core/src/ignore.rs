//! Paths the user asked Deox to leave alone, kept in a text file with one path per line.

use crate::protect::key_of;
use crate::report::Finding;
use anyhow::{bail, Context, Result};
use directories::ProjectDirs;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// `%LOCALAPPDATA%\Deox\data\ignored.txt`, beside the action log.
pub fn default_ignore_path() -> Option<PathBuf> {
    ProjectDirs::from("", "", "Deox").map(|d| d.data_local_dir().join("ignored.txt"))
}

/// Nothing at or below an ignored path is suggested, and neither is a folder that holds one:
/// moving that folder would take the ignored path along.
#[derive(Default)]
pub struct Ignored(Vec<PathBuf>);

impl Ignored {
    /// The list in `file`; empty if there is no such file yet. A file that cannot be read is an
    /// error, so that it is never mistaken for an empty list and overwritten.
    pub fn load(file: &Path) -> Result<Ignored> {
        match fs::read_to_string(file) {
            Ok(text) => Ok(Ignored(text.lines().filter(|line| !line.trim().is_empty()).map(PathBuf::from).collect())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Ignored::default()),
            Err(e) => Err(e).with_context(|| format!("cannot read the ignored paths in {}", file.display())),
        }
    }

    /// Writes the list beside `file` first and then replaces it, so a failure leaves the old one.
    pub fn save(&self, file: &Path) -> Result<()> {
        let text: String = self.0.iter().map(|path| format!("{}\n", path.display())).collect();
        let fresh = file.with_extension("tmp");
        file.parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&fresh, text))
            .and_then(|()| fs::rename(&fresh, file))
            .with_context(|| format!("cannot save the ignored paths to {}", file.display()))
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

    /// Leaves out the findings the user asked not to see. Letter case does not matter, as on
    /// Windows. Findings without a path, such as installed programs, stay.
    pub fn filter(&self, findings: &mut Vec<Finding>) {
        let ignored: Vec<_> = self.0.iter().map(|path| key_of(path)).collect();
        findings.retain(|finding| {
            let key = key_of(&finding.path);
            key.is_empty() || !ignored.iter().any(|i| key.starts_with(i) || i.starts_with(&key))
        });
    }
}
