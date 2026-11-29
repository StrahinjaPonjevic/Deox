//! The cleanup rules the user switched off, kept in a text file with one rule name per line.

use crate::lines;
use crate::report::Finding;
use anyhow::{bail, Context, Result};
use directories::ProjectDirs;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// `%LOCALAPPDATA%\Deox\data\switched-off-rules.txt`, beside the action log.
pub fn default_switches_path() -> Option<PathBuf> {
    ProjectDirs::from("", "", "Deox").map(|d| d.data_local_dir().join("switched-off-rules.txt"))
}

#[derive(Default)]
pub struct SwitchedOff(BTreeSet<String>);

impl SwitchedOff {
    /// The list in `file`; empty if there is no such file yet, an error if it cannot be read.
    pub fn load(file: &Path) -> Result<SwitchedOff> {
        let names = lines::read(file)
            .with_context(|| format!("cannot read the switched off rules in {}", file.display()))?;
        Ok(SwitchedOff(names.into_iter().collect()))
    }

    /// Replaces `file` with this list; a failure leaves the old one.
    pub fn save(&self, file: &Path) -> Result<()> {
        lines::write(file, self.0.iter().cloned())
            .with_context(|| format!("cannot save the switched off rules to {}", file.display()))
    }

    pub fn contains(&self, rule: &str) -> bool {
        self.0.contains(rule)
    }

    pub fn set(&mut self, rule: &str, off: bool) -> Result<()> {
        // A name of several lines would be read back as other names.
        if rule.contains(['\n', '\r']) {
            bail!("the rule \"{rule}\" has a name that cannot be written to the list");
        }
        if off {
            self.0.insert(rule.to_string());
        } else {
            self.0.remove(rule);
        }
        Ok(())
    }

    /// Takes the findings of switched off rules out of `findings` and returns them. They are not
    /// to be suggested, but what they cover is still accounted for.
    pub fn take_from(&self, findings: &mut Vec<Finding>) -> Vec<Finding> {
        let (off, on) = std::mem::take(findings).into_iter().partition(|f| self.contains(&f.rule));
        *findings = on;
        off
    }
}
