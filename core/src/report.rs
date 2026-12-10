use serde::Deserialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
pub enum Category {
    Temp,
    AppCache,
    DevArtifact,
    Duplicate,
    OldLarge,
    OrphanedAppData,
    Bloatware,
    EmptyFolder,
    EmptyFile,
}

/// How much attention a finding needs from the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
pub enum Confidence {
    /// Regenerates on its own.
    Safe,
    /// The user must look before deleting.
    Review,
    /// Informational; removal only through the program's own uninstaller.
    Info,
}

#[derive(Debug, Clone)]
pub struct Finding {
    pub path: PathBuf,
    pub size: u64,
    /// Last change when scanned (files only); deletion is skipped if it differs.
    pub modified: Option<SystemTime>,
    pub category: Category,
    pub confidence: Confidence,
    pub rule: String,
    pub reason: String,
    /// For installed programs: the command or `ms-settings:` link that starts their removal.
    pub uninstall: Option<String>,
    /// For a spare copy among duplicates: the copy that stays.
    pub kept: Option<KeptCopy>,
}

/// The file a spare copy is identical to, as it was when scanned. The copy is removed only while
/// this one is still there and stays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptCopy {
    pub path: PathBuf,
    pub modified: Option<SystemTime>,
    /// Never offered for deletion, so it is not listed among the spare copies if another is kept.
    pub protected: bool,
}

/// Adds the spare copies found by the duplicate search. A file also listed as old and large
/// stays only as a duplicate, which says what it is a copy of, so it is not counted twice.
pub fn add_duplicates(findings: &mut Vec<Finding>, copies: Vec<Finding>) {
    let paths: HashSet<&Path> = copies.iter().map(|copy| copy.path.as_path()).collect();
    findings.retain(|f| f.category != Category::OldLarge || !paths.contains(f.path.as_path()));
    findings.extend(copies);
}

/// Findings of one category with their combined size.
pub struct CategoryGroup<'a> {
    pub category: Category,
    pub total_size: u64,
    /// Position in `Report::findings` and the finding itself, largest first.
    pub items: Vec<(usize, &'a Finding)>,
}

pub struct Report {
    pub findings: Vec<Finding>,
}

impl Report {
    pub fn new(findings: Vec<Finding>) -> Self {
        Report { findings }
    }

    pub fn total_size(&self) -> u64 {
        self.findings.iter().map(|f| f.size).sum()
    }

    /// Groups by category, the group with the most reclaimable space first and duplicates last.
    pub fn groups(&self) -> Vec<CategoryGroup<'_>> {
        let mut sorted: Vec<(usize, &Finding)> = self.findings.iter().enumerate().collect();
        sorted.sort_by_key(|(_, f)| std::cmp::Reverse(f.size));
        let mut groups: Vec<CategoryGroup> = Vec::new();
        for (index, finding) in sorted {
            match groups.iter_mut().find(|g| g.category == finding.category) {
                Some(group) => {
                    group.total_size += finding.size;
                    group.items.push((index, finding));
                }
                None => groups.push(CategoryGroup {
                    category: finding.category,
                    total_size: finding.size,
                    items: vec![(index, finding)],
                }),
            }
        }
        // Duplicates always need a manual choice, so they come after what can be cleaned up at once.
        groups.sort_by_key(|g| (g.category == Category::Duplicate, std::cmp::Reverse(g.total_size)));
        groups
    }
}
