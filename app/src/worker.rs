//! Background jobs, so the window stays responsive. Results come back as messages.

use deox_core::delete::{default_log_path, delete_with_progress, DeleteReport};
use eframe::egui;
use deox_core::dupes::find_duplicates;
use deox_core::ignore::Ignored;
use deox_core::orphans::find_orphaned_appdata;
use deox_core::programs::{installed_programs, AppxRegistry, BloatwareList, WindowsRegistry};
use deox_core::report::{add_duplicates, Finding};
use deox_core::rules::Rules;
use deox_core::scan::{scan_with_folders, Cancel, Index};
use deox_core::treemap::{FolderTree, LiveTree};
use std::path::{Path, PathBuf};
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
    /// The folder with the user's own rule files.
    pub rules: Option<PathBuf>,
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

pub fn spawn_analysis(
    root: PathBuf,
    user: UserFiles,
    cancel: Arc<Cancel>,
    live: Arc<Mutex<LiveTree>>,
    notify: Notifier,
) {
    run_job(notify, move |notify| match analyze(&root, &user, &cancel, &live, notify) {
        Ok(analysis) => notify.send(Msg::Analysis(Box::new(analysis))),
        Err(e) => notify.send(Msg::Failed(format!("The scan could not finish: {e:#}"))),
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
    root: &Path,
    user: &UserFiles,
    cancel: &Cancel,
    live: &Mutex<LiveTree>,
    notify: &Notifier,
) -> anyhow::Result<Analysis> {
    // Read first: if the list cannot be read, nothing may be suggested.
    let ignored = user.ignored.as_deref().map(Ignored::load).transpose()?.unwrap_or_default();
    let (own_rules, skipped_rules) = match user.rules.as_deref() {
        Some(folder) => {
            let (rules, skipped) = Rules::from_user_folder(folder);
            (Some(rules), skipped)
        }
        None => (None, Vec::new()),
    };
    notify.send(Msg::Status("Step 1 of 4: scanning files…".into()));
    let mut last_folder_sent = Instant::now();
    let mut last_sums_sent = Instant::now();
    let index = scan_with_folders(
        root,
        cancel,
        |seen, bytes, path, size| {
            // The window only reads this briefly, a few times a second. A panic elsewhere must not stop the scan.
            live.lock().unwrap_or_else(|e| e.into_inner()).add(path, size);
            // While pausing, every file is reported, so the window shows how far the scan got.
            let pausing = cancel.is_paused();
            if pausing || seen.is_multiple_of(512) {
                notify.send(Msg::Progress(seen, bytes));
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
    let files = index.files.len() as u64;
    let mut unreadable = index.errors.len();
    let cancelled = |findings| Analysis {
        findings,
        files,
        unreadable,
        cancelled: true,
        scanned: None,
        skipped_rules: Vec::new(),
    };
    if index.cancelled {
        return Ok(cancelled(Vec::new()));
    }

    notify.send(Msg::Progress(files, index.files.iter().map(|f| f.size).sum()));
    // The last timer tick may be up to a quarter of a second old, and the list stays on screen for the next steps.
    notify.send(Msg::Folders(largest_folders(live)));
    notify.send(Msg::Status("Step 2 of 4: applying cleanup rules…".into()));
    let mut findings = Rules::builtin()?.evaluate(&index, SystemTime::now());
    if let Some(rules) = &own_rules {
        rules.add_to(&mut findings, &index, SystemTime::now());
    }

    notify.send(Msg::Status("Step 3 of 4: looking for duplicate files…".into()));
    let dupes = find_duplicates(&index, cancel, MIN_DUPLICATE_SIZE, &|stage, done, total| {
        notify.send(Msg::Status(format!("Step 3 of 4: {}… {done} of {total}", stage.to_lowercase())));
    });
    if dupes.cancelled {
        return Ok(cancelled(Vec::new()));
    }
    unreadable += dupes.errors.len();
    add_duplicates(&mut findings, dupes.groups.iter().flat_map(|g| g.findings()).collect());

    notify.send(Msg::Status("Step 4 of 4: reading installed programs…".into()));
    let mut programs = installed_programs(&WindowsRegistry);
    programs.extend(installed_programs(&AppxRegistry));
    findings.extend(find_orphaned_appdata(root, &index, &programs, &findings, SystemTime::now()));
    findings.extend(BloatwareList::builtin()?.evaluate(&programs));
    ignored.filter(&mut findings);

    let tree = FolderTree::build(&index, &findings);
    let scanned = Some(Scanned { index, tree });
    Ok(Analysis { findings, files, unreadable, cancelled: false, scanned, skipped_rules })
}
