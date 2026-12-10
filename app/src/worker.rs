//! Background jobs, so the window stays responsive. Results come back as messages.

use deox_core::delete::{default_log_path, delete_with_progress, DeleteReport};
use deox_core::recycle::{empty_bin, Bin, BinContents};
use eframe::egui;
use deox_core::dupes::{find_duplicates, keep_references};
use deox_core::empty::find_empty;
use deox_core::orphans::find_orphaned_appdata;
use deox_core::path_list::PathList;
use deox_core::programs::{installed_programs, AppxRegistry, BloatwareList, WindowsRegistry};
use deox_core::quick::Area;
use deox_core::report::{add_duplicates, Finding};
use deox_core::rules::Rules;
use deox_core::scan::{scan_parts, Cancel, Index};
use deox_core::switches::SwitchedOff;
use deox_core::treemap::{FolderTree, LiveTree};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// How often the sizes of the folders under the scan root are sent to the window.
const SUMS_INTERVAL: Duration = Duration::from_millis(250);

/// How often the scan reports the folder it is in. Time-based, so the path updates steadily on any drive.
const FOLDER_INTERVAL: Duration = Duration::from_millis(100);

/// Smaller files are not worth comparing: they free next to no space and are the slowest part.
const MIN_DUPLICATE_SIZE: u64 = 64 * 1024;

pub struct Analysis {
    pub findings: Vec<Finding>,
    pub files: u64,
    /// Paths that could not be read (no permission, in use).
    pub unreadable: usize,
    pub cancelled: bool,
    /// `None` when the scan was cancelled.
    pub scanned: Option<Scanned>,
    /// Files with the user's own rules that were left out, each with the reason.
    pub skipped_rules: Vec<String>,
}

/// Where the user's own settings are kept; `None` where there is no such folder.
#[derive(Clone, Default)]
pub struct UserFiles {
    /// The list of ignored paths.
    pub ignored: Option<PathBuf>,
    /// The list of reference folders.
    pub references: Option<PathBuf>,
    /// The folder with the user's own rule files.
    pub rules: Option<PathBuf>,
    /// The list of switched off rules.
    pub switched_off: Option<PathBuf>,
}

/// What a finished scan leaves behind: every file, and the totals the map is drawn from.
pub struct Scanned {
    pub index: Index,
    pub tree: FolderTree,
}

pub enum Msg {
    Status(String),
    /// Files and bytes indexed so far.
    Progress(u64, u64),
    /// Sizes so far of the folders directly under the scan root, largest first.
    Folders(Vec<(String, u64)>),
    /// The folder the scan is currently walking.
    Folder(String),
    /// Items settled so far and the total, while moving to the Recycle Bin.
    Moved(usize, usize),
    Analysis(Box<Analysis>),
    Deleted(DeleteReport),
    /// What the Recycle Bin holds, before the user is asked about emptying it.
    BinContents(BinContents),
    /// What emptying the Recycle Bin deleted.
    Emptied(BinContents),
    Failed(String),
}

/// Reports progress to the window and wakes it up.
#[derive(Clone)]
pub struct Notifier {
    tx: Sender<Msg>,
    ctx: egui::Context,
}

impl Notifier {
    pub fn new(tx: Sender<Msg>, ctx: egui::Context) -> Self {
        Notifier { tx, ctx }
    }

    fn send(&self, msg: Msg) {
        // The receiver is gone only when the window was closed.
        let _ = self.tx.send(msg);
        self.ctx.request_repaint();
    }
}

/// Runs a job on its own thread. A panic becomes an error message; otherwise the window would wait forever.
fn run_job(notify: Notifier, job: impl FnOnce(&Notifier) + Send + 'static) {
    std::thread::spawn(move || {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(&notify))).is_err() {
            notify.send(Msg::Failed("Deox hit an unexpected problem and stopped. Nothing else was changed.".into()));
        }
    });
}

/// What an analysis looks at.
pub enum Target {
    /// Everything in a folder or drive, with duplicates and the totals the explorer shows.
    Folder(PathBuf),
    /// Only these places, for a quick answer: no duplicates, nothing to explore.
    Parts(Vec<Area>),
}

pub fn spawn_analysis(
    target: Target,
    user: UserFiles,
    cancel: Arc<Cancel>,
    live: Arc<Mutex<LiveTree>>,
    notify: Notifier,
) {
    run_job(notify, move |notify| match analyze(target, &user, &cancel, &live, notify) {
        Ok(analysis) => notify.send(Msg::Analysis(Box::new(analysis))),
        Err(e) => notify.send(Msg::Failed(format!("The scan could not finish: {e:#}"))),
    });
}

/// A full Recycle Bin takes a while to count, so even looking happens off the window's thread.
pub fn spawn_bin_query(bin: Bin, notify: Notifier) {
    run_job(notify, move |notify| match (bin.contents)() {
        Ok(found) => notify.send(Msg::BinContents(found)),
        Err(e) => notify.send(Msg::Failed(format!("{e:#}"))),
    });
}

/// Deletes everything in the Recycle Bin for good. The user must have confirmed it.
pub fn spawn_empty(bin: Bin, log: PathBuf, notify: Notifier) {
    run_job(notify, move |notify| match empty_bin(bin, &log) {
        Ok(emptied) => notify.send(Msg::Emptied(emptied)),
        Err(e) => notify.send(Msg::Failed(format!(
            "The Recycle Bin could not be emptied: {e:#}\nSome of what was in it may be gone already."
        ))),
    });
}

pub fn spawn_delete(findings: Vec<Finding>, dry_run: bool, cancel: Arc<Cancel>, notify: Notifier) {
    run_job(notify, move |notify| {
        let Some(log) = default_log_path() else {
            return notify.send(Msg::Failed("Deox can't find a folder for its action log, so nothing was moved.".into()));
        };
        let report_progress = |done: usize, total: usize| {
            // Thousands of small items would otherwise flood the window with messages.
            if done == total || done.is_multiple_of(25) {
                notify.send(Msg::Moved(done, total));
            }
        };
        match delete_with_progress(&findings, dry_run, &log, &report_progress, &cancel) {
            Ok(report) => notify.send(Msg::Deleted(report)),
            Err(e) => notify.send(Msg::Failed(format!(
                "The move could not finish: {e:#}\nSome items may already be in the Recycle Bin. Scan again to refresh the list."
            ))),
        }
    });
}

/// Sizes of the folders directly under the scan root, largest first. Empty folders are left out.
fn largest_folders(live: &Mutex<LiveTree>) -> Vec<(String, u64)> {
    let live = live.lock().unwrap_or_else(|e| e.into_inner());
    let tree = live.tree();
    let children = tree.children_by_size(FolderTree::ROOT);
    children.into_iter().filter(|c| c.1 > 0).map(|(id, size)| (tree.node(id).name.clone(), size)).collect()
}

fn analyze(
    target: Target,
    user: &UserFiles,
    cancel: &Cancel,
    live: &Mutex<LiveTree>,
    notify: &Notifier,
) -> anyhow::Result<Analysis> {
    // Read first: if any of the lists cannot be read, nothing may be suggested.
    let ignored = user.ignored.as_deref().map(PathList::load).transpose()?.unwrap_or_default();
    let references = user.references.as_deref().map(PathList::load).transpose()?.unwrap_or_default();
    let switched_off = user.switched_off.as_deref().map(SwitchedOff::load).transpose()?.unwrap_or_default();
    let (own_rules, skipped_rules) = match user.rules.as_deref() {
        Some(folder) => {
            let (rules, skipped) = Rules::from_user_folder(folder);
            (Some(rules), skipped)
        }
        None => (None, Vec::new()),
    };
    let (whole, areas) = match target {
        Target::Folder(root) => (true, vec![Area { folders: vec![root.clone()], root }]),
        Target::Parts(areas) => (false, areas),
    };
    notify.send(Msg::Status("Step 1 of 4: scanning files…".into()));
    let mut last_folder_sent = Instant::now();
    let mut last_sums_sent = Instant::now();
    let mut indexes: Vec<Index> = Vec::new();
    let (mut files, mut bytes) = (0u64, 0u64);
    for area in &areas {
        let index = scan_parts(
            &area.root,
            &area.folders,
            cancel,
            |seen, size_so_far, path, size| {
                // The window only reads this briefly, a few times a second. A panic elsewhere must not stop the scan.
                live.lock().unwrap_or_else(|e| e.into_inner()).add(path, size);
                // While pausing, every file is reported, so the window shows how far the scan got.
                let pausing = cancel.is_paused();
                if pausing || seen.is_multiple_of(512) {
                    notify.send(Msg::Progress(files + seen, bytes + size_so_far));
                }
                if pausing || last_sums_sent.elapsed() >= SUMS_INTERVAL {
                    last_sums_sent = Instant::now();
                    notify.send(Msg::Folders(largest_folders(live)));
                }
            },
            |folder| {
                // Folders are far more frequent than the window needs to redraw.
                if last_folder_sent.elapsed() >= FOLDER_INTERVAL {
                    last_folder_sent = Instant::now();
                    notify.send(Msg::Folder(folder.display().to_string()));
                }
            },
        );
        files += index.files.len() as u64;
        bytes += index.files.iter().map(|f| f.size).sum::<u64>();
        indexes.push(index);
    }
    let mut unreadable: usize = indexes.iter().map(|index| index.errors.len()).sum();
    let cancelled = |unreadable| Analysis {
        findings: Vec::new(),
        files,
        unreadable,
        cancelled: true,
        scanned: None,
        skipped_rules: Vec::new(),
    };
    if cancel.is_cancelled() {
        return Ok(cancelled(unreadable));
    }

    notify.send(Msg::Progress(files, bytes));
    // The last timer tick may be up to a quarter of a second old, and the list stays on screen for the next steps.
    notify.send(Msg::Folders(largest_folders(live)));
    notify.send(Msg::Status("Step 2 of 4: applying cleanup rules…".into()));
    let builtin = Rules::builtin()?;
    let mut findings = Vec::new();
    for index in &indexes {
        findings.extend(builtin.evaluate(index, SystemTime::now()));
    }
    // Set aside before the user's rules are added, so that a rule of their own can take the place
    // of a built-in one they switched off.
    let mut silenced = switched_off.take_from(&mut findings);
    if let Some(rules) = &own_rules {
        for index in &indexes {
            rules.add_to(&mut findings, index, SystemTime::now());
        }
        silenced.extend(switched_off.take_from(&mut findings));
    }

    if whole {
        notify.send(Msg::Status("Step 3 of 4: looking for duplicate files…".into()));
        for index in &indexes {
            let dupes = find_duplicates(index, cancel, MIN_DUPLICATE_SIZE, &|stage, done, total| {
                notify.send(Msg::Status(format!("Step 3 of 4: {}… {done} of {total}", stage.to_lowercase())));
            });
            if dupes.cancelled {
                return Ok(cancelled(unreadable));
            }
            unreadable += dupes.errors.len();
            add_duplicates(&mut findings, dupes.groups.iter().flat_map(|g| g.findings()).collect());
        }
    }

    notify.send(Msg::Status("Step 4 of 4: reading installed programs…".into()));
    let mut programs = installed_programs(&WindowsRegistry);
    programs.extend(installed_programs(&AppxRegistry));
    // A folder that a switched off rule knows about is no orphan: suggesting all of it would go
    // against the choice to leave it alone.
    for index in &indexes {
        let covered: Vec<Finding> = findings.iter().chain(&silenced).cloned().collect();
        findings.extend(find_orphaned_appdata(&index.root, index, &programs, &covered, SystemTime::now()));
    }
    findings.extend(BloatwareList::builtin()?.evaluate(&programs));
    // Needs the whole tree to tell that a folder holds nothing. What a switched off rule matched
    // stays out, like everything listed already.
    if whole {
        for index in &indexes {
            let covered: Vec<Finding> = findings.iter().chain(&silenced).cloned().collect();
            findings.extend(find_empty(index, &covered));
        }
    }
    // Before the ignored paths go, so that a copy in a reference folder can take over its group.
    keep_references(&mut findings, &references);
    ignored.filter(&mut findings);

    // The totals of a few folders would pass for those of the drive, so there are none.
    let scanned = indexes.pop().filter(|_| whole).map(|index| {
        let tree = FolderTree::build(&index, &findings);
        Scanned { index, tree }
    });
    Ok(Analysis { findings, files, unreadable, cancelled: false, scanned, skipped_rules })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A whole analysis of a folder of its own, with the user's files in another one.
    #[test]
    fn a_switched_off_rule_suggests_nothing_and_the_users_rule_can_take_its_place() {
        // The default temporary folder name starts with a dot, which would hide everything in it.
        let dir = tempfile::Builder::new().prefix("deox-").tempdir().unwrap();
        let long = fs::canonicalize(dir.path()).unwrap();
        let home = PathBuf::from(long.to_string_lossy().trim_start_matches(r"\\?\"));
        let root = home.join("scanned");
        fs::create_dir_all(&root).unwrap();
        let old = fs::File::create(root.join("a.tmp")).unwrap();
        old.set_modified(SystemTime::now() - Duration::from_secs(30 * 86_400)).unwrap();
        drop(old);
        let user = UserFiles {
            ignored: Some(home.join("ignored.txt")),
            references: None,
            rules: Some(home.join("rules")),
            switched_off: Some(home.join("off.txt")),
        };
        let run = || {
            let (tx, _rx) = std::sync::mpsc::channel();
            let notify = Notifier::new(tx, egui::Context::default());
            let live = Mutex::new(LiveTree::new(&root));
            let target = Target::Folder(root.clone());
            let analysis = analyze(target, &user, &Cancel::default(), &live, &notify).unwrap();
            let found = analysis.findings.into_iter().filter(|f| f.path.starts_with(&root));
            found.map(|f| f.rule).collect::<Vec<_>>()
        };
        // The scanned folder is under the temporary folder, so the built-in rule matches.
        assert_eq!(run(), ["User temporary files"]);

        fs::write(home.join("off.txt"), "User temporary files\n").unwrap();
        assert!(run().is_empty());

        fs::create_dir(home.join("rules")).unwrap();
        let mine = "[[rule]]\nname = \"mine\"\ncategory = \"Temp\"\nconfidence = \"Review\"\n\
                    path_glob = \"**/scanned/*.tmp\"\nreason = \"x\"\n";
        fs::write(home.join("rules").join("mine.toml"), mine).unwrap();
        assert_eq!(run(), ["mine"]);

        fs::write(home.join("off.txt"), "User temporary files\nmine\n").unwrap();
        assert!(run().is_empty());

        // A list that cannot be read stops the scan.
        fs::write(home.join("off.txt"), [0xFF, 0xFE]).unwrap();
        let (tx, _rx) = std::sync::mpsc::channel();
        let notify = Notifier::new(tx, egui::Context::default());
        let live = Mutex::new(LiveTree::new(&root));
        assert!(analyze(Target::Folder(root.clone()), &user, &Cancel::default(), &live, &notify).is_err());
    }
}

#[cfg(test)]
mod reference_tests {
    use super::*;

    /// A whole analysis keeps the copy in a reference folder and offers the one outside it,
    /// although the one outside is older.
    #[test]
    fn the_copy_in_a_reference_folder_is_the_one_kept() {
        let dir = tempfile::Builder::new().prefix("deox-").tempdir().unwrap();
        let long = std::fs::canonicalize(dir.path()).unwrap();
        let home = PathBuf::from(long.to_string_lossy().trim_start_matches(r"\\?\"));
        let root = home.join("scanned");
        let (loose, original) = (root.join("loose.bin"), root.join("originals").join("original.bin"));
        std::fs::create_dir_all(original.parent().unwrap()).unwrap();
        for (path, age) in [(&loose, 20), (&original, 10)] {
            std::fs::write(path, vec![7; MIN_DUPLICATE_SIZE as usize]).unwrap();
            let file = std::fs::File::options().write(true).open(path).unwrap();
            file.set_modified(SystemTime::now() - Duration::from_secs(age * 86_400)).unwrap();
        }
        let list = home.join("references.txt");
        std::fs::write(&list, format!("{}\n", original.parent().unwrap().display())).unwrap();
        let user = UserFiles { references: Some(list), ..UserFiles::default() };
        let (tx, _rx) = std::sync::mpsc::channel();
        let notify = Notifier::new(tx, egui::Context::default());
        let live = Mutex::new(LiveTree::new(&root));

        let analysis = analyze(Target::Folder(root.clone()), &user, &Cancel::default(), &live, &notify).unwrap();

        let copies: Vec<_> = analysis.findings.into_iter().filter_map(|f| Some((f.path, f.kept?.path))).collect();
        assert_eq!(copies, [(loose, original)]);
    }
}

#[cfg(test)]
mod quick_tests {
    use super::*;

    /// A quick analysis finds what the rules name in its folders, and neither compares files nor
    /// keeps totals.
    #[test]
    fn a_scan_of_parts_skips_duplicates_and_keeps_no_totals() {
        let dir = tempfile::Builder::new().prefix("deox-").tempdir().unwrap();
        let long = std::fs::canonicalize(dir.path()).unwrap();
        let home = PathBuf::from(long.to_string_lossy().trim_start_matches(r"\\?\"));
        let part = home.join("part");
        std::fs::create_dir_all(&part).unwrap();
        for name in ["a.bin", "b.bin"] {
            let file = std::fs::File::create(part.join(name)).unwrap();
            file.set_len(MIN_DUPLICATE_SIZE).unwrap();
            file.set_modified(SystemTime::now() - Duration::from_secs(30 * 86_400)).unwrap();
        }
        let drive: PathBuf = home.ancestors().last().unwrap().into();
        let target = Target::Parts(vec![Area { root: drive.clone(), folders: vec![part.clone()] }]);
        let (tx, _rx) = std::sync::mpsc::channel();
        let notify = Notifier::new(tx, egui::Context::default());
        let live = Mutex::new(LiveTree::new(&drive));

        let analysis = analyze(target, &UserFiles::default(), &Cancel::default(), &live, &notify).unwrap();

        assert_eq!(analysis.files, 2);
        assert!(analysis.scanned.is_none());
        let found: Vec<_> = analysis.findings.iter().filter(|f| f.path.starts_with(&part)).collect();
        assert_eq!(found.len(), 2, "both are old temporary files");
        assert!(found.iter().all(|f| f.rule == "User temporary files"));
    }
}
