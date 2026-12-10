#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod extensions;
mod history_dialog;
mod map;
mod rules_dialog;
mod tree;
mod ui;
mod worker;

use anyhow::Context as _;
use deox_core::delete::{default_log_path, launch_uninstaller, DeleteReport, Outcome};
use deox_core::dupes::{keep_by, keep_references, keep_this, Keep};
use deox_core::path_list::{default_ignore_path, default_reference_path, PathList};
use deox_core::quick::quick_areas;
use deox_core::recycle::{Bin, BinContents};
use deox_core::rules::default_rules_folder;
use deox_core::report::{Category, Confidence, Finding, Report};
use deox_core::scan::Cancel;
use deox_core::switches::{default_switches_path, SwitchedOff};
use deox_core::treemap::{FolderTree, LiveTree};
use eframe::egui::{self, Color32, RichText};
use actions::Action;
use extensions::FileTypes;
use history_dialog::{HistoryChoice, HistoryDialog};
use map::{Coloring, LiveMap, MapState, Pick};
use rules_dialog::{Choice, RulesDialog};
use tree::{Entry, TreeState};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use ui::{
    category_name, cell, confidence_tag, configure_theme, dialog_width, disclosure_icon, human, items, legend_line, level_glyph,
    name_checkbox, paths, reclaim_strip, scan_step, share_bar, step_ticks, sweep, CHECK_W, ITEM_INDENT, REVEAL_SECS, SIZE_W, TAG_W,
};
use worker::{Msg, Notifier, Scanned, Target, UserFiles};

/// Rows shown in the list of skipped items; longer lists are summarized.
const MAX_LISTED_SKIPS: usize = 200;
/// Width of the centered column on the start screen.
const START_COLUMN: f32 = 600.0;
/// What a quick scan looks at, in a few words.
const QUICK_CAPTION: &str = "Temporary files, caches and Downloads only";
/// Height the directory tree leaves to the map and its description.
const MAP_ROOM: f32 = 310.0;
/// The narrowest the extension list beside the directory tree gets.
const LIST_WIDTH: f32 = 220.0;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1000.0, 700.0])
            .with_min_inner_size([780.0, 520.0])
            .with_title("Deox")
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).expect("the bundled icon is a PNG"),
            ),
        ..Default::default()
    };
    eframe::run_native(
        "Deox",
        options,
        Box::new(|cc| {
            configure_theme(&cc.egui_ctx);
            let mut app = DeoxApp::new(cc.egui_ctx.clone());
            // Set here and not in `new`, so that tests never touch the user's own files or Recycle Bin.
            app.use_ignore_file(default_ignore_path());
            app.use_reference_file(default_reference_path());
            app.rules_folder = default_rules_folder();
            app.switches_file = default_switches_path();
            app.log_file = default_log_path();
            app.bin = Some(Bin::SYSTEM);
            Ok(Box::new(app))
        }),
    )
}

#[derive(PartialEq)]
enum Phase {
    Idle,
    Scanning,
    Deleting,
}

enum Row {
    Header { category: Category, total: u64, count: usize },
    /// The copy that stays, above the spare copies of it, of which `first` is one.
    Kept { first: usize, copies: usize },
    Item(usize),
}

struct Results {
    report: Report,
    /// The report's groups as positions in its findings, so that filtering does not sort again.
    groups: Vec<(Category, Vec<usize>)>,
    files: u64,
    unreadable: usize,
    /// Updated after a move, so what was moved leaves the map as well.
    scanned: Option<Scanned>,
}

impl Results {
    fn new(findings: Vec<Finding>, files: u64, unreadable: usize, scanned: Option<Scanned>) -> Results {
        let report = Report::new(findings);
        let groups =
            report.groups().into_iter().map(|g| (g.category, g.items.into_iter().map(|(i, _)| i).collect())).collect();
        Results { report, groups, files, unreadable, scanned }
    }

    fn tree(&self) -> Option<&FolderTree> {
        self.scanned.as_ref().map(|scanned| &scanned.tree)
    }
}

/// What the results show.
#[derive(PartialEq, Clone, Copy)]
enum Tab {
    /// Where the space went.
    Explorer,
    /// What can be removed.
    Cleanup,
}

/// How a running scan shows the folders measured so far.
#[derive(PartialEq, Clone, Copy)]
enum View {
    List,
    Map,
}

struct DeoxApp {
    ctx: egui::Context,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    cancel: Arc<Cancel>,
    phase: Phase,
    root: String,
    /// The folder the running scan was started on; the input field may change meanwhile.
    scan_root: String,
    drives: Vec<String>,
    /// Drive root, total and free bytes of the local fixed drives, read once at start.
    drive_space: Vec<(String, u64, u64)>,
    status: String,
    files_seen: u64,
    bytes_seen: u64,
    /// Largest folders under the scan root so far, in display order (see `map::stable_order`).
    live_folders: Vec<(String, u64)>,
    live_reordered: Instant,
    /// The scan's folder tree as it grows, shared with the worker that fills it.
    live_tree: Option<Arc<Mutex<LiveTree>>>,
    /// List or map of the folders while scanning. The list stays the default until the map is proven on a large drive.
    scan_view: View,
    live_map: LiveMap,
    /// Items settled and total while a move or check is running.
    move_progress: (usize, usize),
    move_cancel: Arc<Cancel>,
    /// Narrows the result list to names and paths containing this text.
    filter: String,
    /// Per finding: whether it passes the current filter.
    visible: Vec<bool>,
    tab: Tab,
    /// The folder shown in the map, as a node of the folder tree.
    map: MapState,
    /// The directory tree above the map.
    directory: TreeState,
    /// The colors of the extension list and the map.
    file_types: FileTypes,
    /// Row highlighted for keyboard control, as a position in `rows`.
    cursor_row: Option<usize>,
    /// Scroll offset to apply on the next frame, set when the cursor leaves the view.
    scroll_to: Option<f32>,
    /// Last known scroll offset and viewport height of the result list.
    scroll_state: (f32, f32),
    /// The folder the scan reported most recently.
    scan_folder: String,
    results: Option<Results>,
    /// Time of the last finished scan, for the bar that fills in under the headline.
    reveal_start: f64,
    rows: Vec<Row>,
    collapsed: HashSet<Category>,
    selected: HashSet<usize>,
    confirm_delete: bool,
    dry_run: bool,
    last_delete: Option<(DeleteReport, bool)>,
    pending_uninstall: Option<usize>,
    /// The file that keeps the ignored paths, and the paths in it.
    ignore_file: Option<PathBuf>,
    ignored: PathList,
    show_ignored: bool,
    /// The file that keeps the reference folders, and the folders in it.
    reference_file: Option<PathBuf>,
    references: PathList,
    show_references: bool,
    /// The folder with the user's own rule files.
    rules_folder: Option<PathBuf>,
    /// The file that keeps the switched off rules, and the window that edits it while open.
    switches_file: Option<PathBuf>,
    rules_dialog: Option<RulesDialog>,
    /// The action log, and the window that shows it while open.
    log_file: Option<PathBuf>,
    history: Option<HistoryDialog>,
    /// The Recycle Bin to empty, and what it holds while the user is asked about that.
    bin: Option<Bin>,
    confirm_empty: Option<BinContents>,
    /// Something that went as asked and is worth saying.
    notice: Option<String>,
    error: Option<String>,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetLogicalDrives() -> u32;
    fn GetDriveTypeW(root: *const u16) -> u32;
    fn GetDiskFreeSpaceExW(dir: *const u16, available: *mut u64, total: *mut u64, free: *mut u64) -> i32;
}

const DRIVE_FIXED: u32 = 3;

/// Total and free bytes of a local fixed drive. Removable, network and optical drives are skipped
/// because asking them can block while a disc spins up or a share times out.
fn drive_space(root: &str) -> Option<(u64, u64)> {
    let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
    let (mut available, mut total, mut free) = (0u64, 0u64, 0u64);
    // SAFETY: `wide` is a NUL-terminated string and the out pointers refer to live locals.
    unsafe {
        if GetDriveTypeW(wide.as_ptr()) != DRIVE_FIXED || GetDiskFreeSpaceExW(wide.as_ptr(), &mut available, &mut total, &mut free) == 0 {
            return None;
        }
    }
    Some((total, free))
}

/// Root, total and free bytes of those of `drives` that are local fixed drives.
fn drive_spaces(drives: &[String]) -> Vec<(String, u64, u64)> {
    drives.iter().filter_map(|d| drive_space(d).map(|(total, free)| (d.clone(), total, free))).collect()
}

/// Mounted drive roots from the system's drive bitmask; unlike probing each letter, this
/// never touches an empty floppy or a disconnected network drive.
fn logical_drives() -> Vec<String> {
    // SAFETY: the call takes no arguments and only returns a bitmask.
    let mask = unsafe { GetLogicalDrives() };
    ('A'..='Z').enumerate().filter(|(i, _)| mask & (1 << i) != 0).map(|(_, c)| format!("{c}:\\")).collect()
}

impl DeoxApp {
    fn new(ctx: egui::Context) -> Self {
        let (tx, rx) = channel();
        let drives = logical_drives();
        let drive_space = drive_spaces(&drives);
        DeoxApp {
            drive_space,
            ctx,
            tx,
            rx,
            cancel: Arc::new(Cancel::default()),
            phase: Phase::Idle,
            root: String::new(),
            scan_root: String::new(),
            drives,
            status: String::new(),
            files_seen: 0,
            bytes_seen: 0,
            live_folders: Vec::new(),
            live_reordered: Instant::now(),
            live_tree: None,
            scan_view: View::List,
            live_map: LiveMap::default(),
            move_progress: (0, 0),
            move_cancel: Arc::new(Cancel::default()),
            filter: String::new(),
            visible: Vec::new(),
            tab: Tab::Explorer,
            map: MapState::default(),
            directory: TreeState::default(),
            file_types: FileTypes::default(),
            cursor_row: None,
            scroll_to: None,
            scroll_state: (0.0, 0.0),
            scan_folder: String::new(),
            results: None,
            reveal_start: 0.0,
            rows: Vec::new(),
            collapsed: HashSet::new(),
            selected: HashSet::new(),
            confirm_delete: false,
            // A first run should show what would happen before anything is moved.
            dry_run: true,
            last_delete: None,
            pending_uninstall: None,
            ignore_file: None,
            ignored: PathList::default(),
            show_ignored: false,
            reference_file: None,
            references: PathList::default(),
            show_references: false,
            rules_folder: None,
            switches_file: None,
            rules_dialog: None,
            log_file: None,
            history: None,
            bin: None,
            confirm_empty: None,
            notice: None,
            error: None,
        }
    }

    fn notifier(&self) -> Notifier {
        Notifier::new(self.tx.clone(), self.ctx.clone())
    }

    fn start_scan(&mut self) {
        // "Copy as path" in Explorer wraps the path in quotes.
        let mut root = self.root.trim().trim_matches('"').trim().to_string();
        if root.ends_with(':') {
            root.push('\\');
        }
        let root = PathBuf::from(root);
        if !root.is_dir() {
            self.error = Some(format!(
                "\"{}\" is not a folder or drive. Enter a path such as C:\\Users\\you, or choose one with Browse.",
                root.display()
            ));
            return;
        }
        self.begin_scan(root.display().to_string(), &root.clone(), Target::Folder(root));
    }

    /// Looks only where temporary files, caches and downloads collect.
    fn start_quick_scan(&mut self) {
        let areas = quick_areas();
        let Some(drive) = areas.first().map(|area| area.root.clone()) else {
            self.error = Some("Deox found none of the folders a quick scan looks at.".into());
            return;
        };
        self.begin_scan("Quick scan".into(), &drive, Target::Parts(areas));
    }

    /// Resets the window for a new scan, headed by `title`, and starts it.
    fn begin_scan(&mut self, title: String, root: &std::path::Path, target: Target) {
        self.scan_root = title;
        self.cancel = Arc::new(Cancel::default());
        self.phase = Phase::Scanning;
        self.files_seen = 0;
        self.bytes_seen = 0;
        self.live_folders.clear();
        self.live_map = LiveMap::default();
        let live = Arc::new(Mutex::new(LiveTree::new(root)));
        self.live_tree = Some(live.clone());
        self.scan_folder.clear();
        self.status = "Starting scan…".into();
        self.results = None;
        self.rows.clear();
        self.selected.clear();
        let user = UserFiles {
            ignored: self.ignore_file.clone(),
            references: self.reference_file.clone(),
            rules: self.rules_folder.clone(),
            switched_off: self.switches_file.clone(),
        };
        worker::spawn_analysis(target, user, self.cancel.clone(), live, self.notifier());
    }

    fn modal_open(&self) -> bool {
        self.confirm_delete
            || self.last_delete.is_some()
            || self.pending_uninstall.is_some()
            || self.show_ignored
            || self.show_references
            || self.rules_dialog.is_some()
            || self.history.is_some()
            || self.confirm_empty.is_some()
            || self.notice.is_some()
            || self.error.is_some()
    }

    /// Counts what the Recycle Bin holds, to ask about emptying it.
    fn ask_to_empty(&mut self) {
        let (Some(bin), Some(_)) = (self.bin, &self.log_file) else {
            self.error = Some("Deox can't find a folder for its action log, so the Recycle Bin was left alone.".into());
            return;
        };
        self.show_progress("Looking into the Recycle Bin…");
        worker::spawn_bin_query(bin, self.notifier());
    }

    fn begin_empty(&mut self) {
        let (Some(bin), Some(log)) = (self.bin, self.log_file.clone()) else { return };
        self.show_progress("Emptying the Recycle Bin…");
        worker::spawn_empty(bin, log, self.notifier());
    }

    /// Shows the waiting screen for a job that reports no count of its own.
    fn show_progress(&mut self, status: &str) {
        self.phase = Phase::Deleting;
        self.move_progress = (0, 0);
        self.status = status.into();
    }

    fn open_history(&mut self) {
        let Some(log) = &self.log_file else {
            self.error = Some("Deox can't find a folder for the action log.".into());
            return;
        };
        match HistoryDialog::open(log) {
            Ok(dialog) => self.history = Some(dialog),
            Err(e) => self.error = Some(format!("{e:#}")),
        }
    }

    fn open_rules(&mut self) {
        let Some(list) = &self.switches_file else {
            self.error = Some("Deox can't find a folder for the list of switched off rules.".into());
            return;
        };
        match RulesDialog::open(self.rules_folder.as_deref(), list) {
            Ok(dialog) => self.rules_dialog = Some(dialog),
            Err(e) => self.error = Some(format!("{e:#}")),
        }
    }

    /// Saves the new state of a rule. A rule switched off takes its suggestions off the screen.
    fn switch_rule(&mut self, rule: &str, off: bool) {
        let Some(file) = &self.switches_file else { return };
        // Read again, so that a list that cannot be read is never overwritten.
        let changed = SwitchedOff::load(file).and_then(|mut list| {
            list.set(rule, off)?;
            list.save(file)?;
            Ok(list)
        });
        match changed {
            Ok(list) => {
                if let Some(dialog) = &mut self.rules_dialog {
                    dialog.off = list;
                }
                if off {
                    self.update_results(&HashSet::new(), |findings| findings.retain(|f| f.rule != rule));
                    self.directory.flags_changed();
                }
            }
            Err(e) => self.error = Some(format!("{e:#}")),
        }
    }

    /// Where the ignored paths are kept, and what is there now.
    fn use_ignore_file(&mut self, file: Option<PathBuf>) {
        self.ignored = self.load_list(file.as_deref());
        self.ignore_file = file;
    }

    /// Where the reference folders are kept, and what is there now.
    fn use_reference_file(&mut self, file: Option<PathBuf>) {
        self.references = self.load_list(file.as_deref());
        self.reference_file = file;
    }

    /// The list in `file`; an empty one, and the reason on screen, if it cannot be read.
    fn load_list(&mut self, file: Option<&std::path::Path>) -> PathList {
        file.map_or_else(|| Ok(PathList::default()), PathList::load).unwrap_or_else(|e| {
            self.error = Some(format!("{e:#}"));
            PathList::default()
        })
    }

    /// Changes the ignored paths on disk. Returns whether the change was saved.
    fn change_ignored(&mut self, change: impl FnOnce(&mut PathList) -> anyhow::Result<()>) -> bool {
        match change_list(self.ignore_file.as_deref(), change) {
            Ok(list) => {
                self.ignored = list;
                true
            }
            Err(e) => {
                self.error = Some(format!("{e:#}"));
                false
            }
        }
    }

    /// Remembers `folder` as one that holds originals, and has the duplicates follow.
    fn add_reference(&mut self, folder: &std::path::Path) {
        match change_list(self.reference_file.as_deref(), |list| list.add(folder)) {
            Ok(references) => {
                self.change_kept(|findings| keep_references(findings, &references));
                self.references = references;
            }
            Err(e) => self.error = Some(format!("{e:#}")),
        }
    }

    /// Applies a new choice of the copies to keep. A selected copy that is kept now hands its
    /// selection to the copy that takes its place among the spare ones.
    fn change_kept(&mut self, change: impl FnOnce(&mut Vec<Finding>) -> Vec<(PathBuf, PathBuf)>) {
        let Some(results) = &self.results else { return };
        let spares = self.selected.iter().filter_map(|i| results.report.findings.get(*i)).filter(|f| f.kept.is_some());
        let selected: HashSet<PathBuf> = spares.map(|f| f.path.clone()).collect();
        let mut swaps = Vec::new();
        let ignored = std::mem::take(&mut self.ignored);
        self.update_results(&HashSet::new(), |findings| {
            swaps = change(findings);
            // A copy that was kept until now may be one the user asked to leave alone.
            ignored.filter(findings);
        });
        self.ignored = ignored;
        let heirs: HashSet<PathBuf> =
            swaps.into_iter().filter(|(kept, _)| selected.contains(kept)).map(|(_, spare)| spare).collect();
        if let Some(results) = &self.results {
            let findings = results.report.findings.iter().enumerate();
            self.selected.extend(findings.filter(|(_, f)| f.kept.is_some() && heirs.contains(&f.path)).map(|(i, _)| i));
        }
        // The files are the same, so the tree keeps its place and only reads the flags again.
        self.directory.flags_changed();
    }

    fn begin_delete(&mut self, findings: Vec<Finding>, dry_run: bool) {
        self.phase = Phase::Deleting;
        self.move_progress = (0, findings.len());
        self.move_cancel = Arc::new(Cancel::default());
        self.status = if dry_run { "Checking the selected items…".into() } else { "Moving the selected items to the Recycle Bin…".into() };
        worker::spawn_delete(findings, dry_run, self.move_cancel.clone(), self.notifier());
    }

    fn set_results(&mut self, findings: Vec<Finding>, files: u64, unreadable: usize, scanned: Option<Scanned>) {
        // Only regenerating caches start selected; everything else is the user's call.
        self.selected =
            findings.iter().enumerate().filter(|(_, f)| f.confidence == Confidence::Safe).map(|(i, _)| i).collect();
        self.tab = if scanned.is_some() { Tab::Explorer } else { Tab::Cleanup };
        self.file_types = scanned.as_ref().map(|s| FileTypes::new(&s.tree)).unwrap_or_default();
        self.results = Some(Results::new(findings, files, unreadable, scanned));
        // Long lists where each item needs a look would push everything else off screen; the user opens them on purpose.
        self.collapsed.extend([Category::Duplicate, Category::EmptyFolder, Category::EmptyFile]);
        self.map = MapState::default();
        self.directory = TreeState::default();
        self.reveal_start = self.ctx.input(|i| i.time);
        self.rebuild_rows();
    }

    fn rebuild_rows(&mut self) {
        self.rows.clear();
        let Some(results) = &self.results else { return };
        let needle = self.filter.trim().to_lowercase();
        self.visible = results.report.findings.iter().map(|f| matches_filter(f, &needle)).collect();
        for (category, items) in &results.groups {
            let shown: Vec<usize> = items.iter().copied().filter(|i| self.visible[*i]).collect();
            if shown.is_empty() {
                continue;
            }
            self.rows.push(Row::Header {
                category: *category,
                total: shown.iter().map(|i| results.report.findings[*i].size).sum(),
                count: shown.len(),
            });
            if self.collapsed.contains(category) {
                continue;
            }
            if *category == Category::Duplicate {
                self.rows.extend(duplicate_rows(&results.report.findings, shown));
            } else {
                self.rows.extend(shown.into_iter().map(Row::Item));
            }
        }
        self.cursor_row = self.cursor_row.filter(|c| *c < self.rows.len());
    }

    fn live_folder_list(&self, ui: &mut egui::Ui) {
        const SHOWN: usize = 8;
        let Some(largest) = self.live_folders.iter().map(|f| f.1).max().filter(|m| *m > 0) else { return };
        ui.add_space(12.0);
        ui.label(RichText::new("Largest folders so far").weak());
        let width = ui.available_width().min(720.0);
        // Steel, not rust: rust means "can be freed", and nothing has been judged yet.
        let (bar, track) = if ui.visuals().dark_mode {
            (Color32::from_rgb(0x5B, 0x6B, 0x78), Color32::from_rgb(0x2A, 0x33, 0x3B))
        } else {
            (Color32::from_rgb(0x87, 0x95, 0xA1), Color32::from_rgb(0xD2, 0xD9, 0xDE))
        };
        let text = ui.visuals().text_color();
        for (name, size) in self.live_folders.iter().take(SHOWN) {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 22.0), egui::Sense::hover());
            let name_w = 150.0;
            let size_w = 80.0;
            let track_rect = egui::Rect::from_min_max(
                rect.left_top() + egui::vec2(name_w, 5.0),
                rect.right_bottom() - egui::vec2(size_w, 5.0),
            );
            // Keyed by folder, so a row that moves keeps its own bar width instead of inheriting its neighbour's.
            let share = ui.ctx().animate_value_with_time(egui::Id::unique(("live_folder", name)), *size as f32 / largest as f32, 0.3);
            let fill = egui::Rect::from_min_size(track_rect.min, egui::vec2(track_rect.width() * share, track_rect.height()));
            let painter = ui.painter();
            painter.rect_filled(track_rect, 2.0, track);
            painter.rect_filled(fill, 2.0, bar);
            let name_font = egui::TextStyle::Body.resolve(ui.style());
            // One line, cut at the bar: a long name must not wrap into the rows around it.
            let shown = painter.layout_no_wrap(name.clone(), name_font, text);
            let name_clip = egui::Rect::from_min_max(rect.left_top(), egui::pos2(rect.left() + name_w - 8.0, rect.bottom()));
            painter
                .with_clip_rect(name_clip)
                .galley(egui::pos2(rect.left(), rect.center().y - shown.size().y / 2.0), shown, text);
            painter.text(
                egui::pos2(rect.right(), rect.center().y),
                egui::Align2::RIGHT_CENTER,
                human(*size),
                egui::TextStyle::Monospace.resolve(ui.style()),
                text,
            );
        }
        if self.live_folders.len() > SHOWN {
            ui.label(RichText::new(format!("+ {} smaller", self.live_folders.len() - SHOWN)).weak());
        }
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Status(s) => self.status = s,
            Msg::Progress(n, bytes) => (self.files_seen, self.bytes_seen) = (n, bytes),
            Msg::Folders(folders) => map::stable_order(&mut self.live_folders, folders, &mut self.live_reordered),
            Msg::Folder(folder) => self.scan_folder = folder,
            Msg::Moved(done, total) => self.move_progress = (done, total),
            Msg::Analysis(a) => {
                self.phase = Phase::Idle;
                self.live_tree = None;
                self.live_map = LiveMap::default();
                self.files_seen = a.files;
                if a.cancelled {
                    self.status = "Scan cancelled.".into();
                } else {
                    self.status = String::new();
                    self.set_results(a.findings, a.files, a.unreadable, a.scanned);
                    if !a.skipped_rules.is_empty() {
                        self.error = Some(format!(
                            "The scan finished, but some of your rule files were skipped:\n\n{}",
                            a.skipped_rules.join("\n")
                        ));
                    }
                }
            }
            Msg::Deleted(report) => {
                self.phase = Phase::Idle;
                let moved: HashSet<PathBuf> =
                    report.entries.iter().filter(|e| e.outcome == Outcome::Deleted).map(|e| e.path.clone()).collect();
                if !moved.is_empty() {
                    self.drop_findings(&moved);
                }
                self.last_delete = Some((report, self.dry_run));
            }
            Msg::BinContents(found) => {
                self.phase = Phase::Idle;
                self.status.clear();
                if found.items == 0 {
                    self.notice = Some("The Recycle Bin is already empty.".into());
                } else {
                    self.confirm_empty = Some(found);
                }
            }
            Msg::Emptied(emptied) => {
                self.phase = Phase::Idle;
                self.status.clear();
                self.drive_space = drive_spaces(&self.drives);
                // The explorer still shows what the bin held.
                let rescan = if self.results.is_some() { " Scan again to see the new sizes." } else { "" };
                self.notice = Some(format!(
                    "Deleted {} ({}) from the Recycle Bin for good.{rescan}",
                    items(emptied.items as usize),
                    human(emptied.bytes)
                ));
            }
            Msg::Failed(message) => {
                self.phase = Phase::Idle;
                self.status.clear();
                self.live_tree = None;
                self.live_map = LiveMap::default();
                self.error = Some(message);
            }
        }
    }

    /// Removes findings that are gone from disk and keeps the rest selected as before.
    fn drop_findings(&mut self, gone: &HashSet<PathBuf>) {
        // What was inside a moved folder is gone with it.
        let went = |path: &std::path::Path| path.ancestors().any(|a| gone.contains(a));
        // A spare copy whose kept copy went is no longer known to have another one.
        let orphaned = |f: &Finding| f.kept.as_ref().is_some_and(|kept| went(&kept.path));
        self.update_results(gone, |findings| findings.retain(|f| !went(&f.path) && !orphaned(f)));
        self.directory.tree_rebuilt();
    }

    /// Narrows the findings with `narrow`, keeping the others selected as before, takes `gone` out
    /// of the scanned files and redraws the totals.
    fn update_results(&mut self, gone: &HashSet<PathBuf>, narrow: impl FnOnce(&mut Vec<Finding>)) {
        let Some(mut results) = self.results.take() else { return };
        let keep_selected: HashSet<PathBuf> =
            self.selected.iter().filter_map(|i| results.report.findings.get(*i)).map(|f| f.path.clone()).collect();
        let mut findings = results.report.findings;
        narrow(&mut findings);
        self.selected =
            findings.iter().enumerate().filter(|(_, f)| keep_selected.contains(&f.path)).map(|(i, _)| i).collect();
        if let Some(Scanned { index, tree }) = &mut results.scanned {
            // shortcut: rebuilt on the window's thread, about 0.4 s for 680,000 files; move it to
            // the worker if the pause after a move becomes noticeable.
            if !gone.is_empty() {
                index.remove(&gone.iter().map(PathBuf::as_path).collect());
            }
            *tree = FolderTree::build(index, &findings);
            self.file_types.tree_rebuilt(tree);
        }
        self.map.tree_rebuilt();
        self.results = Some(Results::new(findings, results.files, results.unreadable, results.scanned));
        self.rebuild_rows();
    }

    /// Remembers `path` as one to leave alone and takes its suggestions off the screen.
    fn ignore(&mut self, path: &std::path::Path) {
        if !self.change_ignored(|list| list.add(path)) {
            return;
        }
        let ignored = std::mem::take(&mut self.ignored);
        self.update_results(&HashSet::new(), |findings| ignored.filter(findings));
        self.ignored = ignored;
        // The files are the same, so the tree keeps its place and only reads the flags again.
        self.directory.flags_changed();
    }

    fn selected_findings(&self) -> Vec<Finding> {
        let Some(results) = &self.results else { return Vec::new() };
        let mut indices: Vec<usize> = self.selected.iter().copied().collect();
        indices.sort_unstable();
        indices.into_iter().map(|i| results.report.findings[i].clone()).collect()
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let idle = self.phase == Phase::Idle;
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label("Folder or drive:");
            // The field gives up width so that the buttons after it, one per drive among them, fit on its line.
            let buttons = 330.0 + 40.0 * self.drives.len() as f32;
            let width = (ui.available_size_before_wrap().x - buttons).clamp(160.0, 360.0);
            let field = ui.add_enabled(
                idle,
                egui::TextEdit::singleline(&mut self.root).desired_width(width).hint_text(r"C:\Users\you"),
            );
            if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && idle && !self.root.trim().is_empty() {
                self.start_scan();
            }
            if ui.add_enabled(idle, egui::Button::new("Browse…")).clicked() {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    self.root = dir.display().to_string();
                }
            }
            for drive in self.drives.clone() {
                if ui.add_enabled(idle, egui::Button::new(drive.trim_end_matches('\\'))).clicked() {
                    self.root = drive;
                }
            }
            ui.separator();
            match self.phase {
                Phase::Scanning => {
                    let label = if self.cancel.is_paused() { "Resume" } else { "Pause" };
                    let pause = ui.add_enabled(!self.cancel.is_cancelled(), egui::Button::new(label));
                    if pause.on_hover_text("Space").clicked() {
                        self.toggle_pause();
                    }
                    if ui.button("Cancel").clicked() {
                        self.cancel.cancel();
                        self.status = "Cancelling…".into();
                    }
                }
                _ => {
                    if ui.add_enabled(idle && !self.root.trim().is_empty(), egui::Button::new("Scan")).clicked() {
                        self.start_scan();
                    }
                    let quick = ui.add_enabled(idle, egui::Button::new("Quick scan"));
                    if quick.on_hover_text(QUICK_CAPTION).clicked() {
                        self.start_quick_scan();
                    }
                    ui.separator();
                    let history = ui.add_enabled(idle, egui::Button::new("History"));
                    if history.on_hover_text("What was moved to the Recycle Bin, and emptying it").clicked() {
                        self.open_history();
                    }
                }
            }
        });
        ui.add_space(6.0);
    }

    fn toggle_pause(&mut self) {
        if self.cancel.is_paused() {
            self.cancel.resume();
        } else {
            self.cancel.pause();
        }
    }

    /// Left-aligned with fixed offsets, so switching between List and Map changes only what is below the header.
    fn scan_screen(&mut self, ui: &mut egui::Ui) {
        // A focused button takes Space for itself.
        let space_is_free = ui.is_enabled() && ui.memory(|m| m.focused()).is_none();
        if space_is_free
            && !self.cancel.is_cancelled()
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Space))
        {
            self.toggle_pause();
            ui.ctx().request_repaint();
        }
        let paused = self.cancel.is_paused() && !self.cancel.is_cancelled();
        ui.add_space(20.0);
        ui.add(egui::Label::new(RichText::new(&self.scan_root).weak()).truncate());
        ui.label(RichText::new(human(self.bytes_seen)).monospace().size(40.0));
        ui.label(format!("{} files checked", self.files_seen));
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            step_ticks(ui, scan_step(&self.status));
            if paused {
                ui.label(RichText::new("Paused. Press Space or Resume to carry on.").strong());
            } else {
                ui.label(&self.status);
            }
        });
        ui.add_space(6.0);
        sweep(ui, !paused);
        ui.add_space(6.0);
        // Always one line tall, so the controls below stay put before the first folder is known.
        let current = if self.scan_folder.is_empty() { " " } else { &self.scan_folder };
        ui.add(egui::Label::new(RichText::new(current).weak().small()).truncate());
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.scan_view, View::List, "List");
            ui.selectable_value(&mut self.scan_view, View::Map, "Map");
        });
        if self.scan_view == View::Map {
            map::live_map_view(ui, self.live_tree.as_ref(), &mut self.live_map);
        } else {
            self.live_folder_list(ui);
        }
    }

    fn central(&mut self, ui: &mut egui::Ui) {
        match self.phase {
            Phase::Scanning => self.scan_screen(ui),
            Phase::Deleting => self.deleting_screen(ui),
            // With several drives the cards can be taller than a small window.
            Phase::Idle if self.results.is_none() => {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.start_screen(ui));
            }
            Phase::Idle => self.results_screen(ui),
        }
    }

    fn deleting_screen(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(120.0);
            ui.spinner();
            ui.add_space(8.0);
            ui.label(&self.status);
            let (done, total) = self.move_progress;
            if total > 0 {
                ui.add_space(8.0);
                ui.add(egui::ProgressBar::new(done as f32 / total as f32).desired_width(360.0));
                ui.label(format!("{done} of {total}"));
                ui.add_space(8.0);
                ui.label(RichText::new("Many small files take a few minutes. Please keep Deox open.").weak());
                ui.add_space(8.0);
                if ui.button("Stop after this batch").clicked() {
                    self.move_cancel.cancel();
                    self.status = "Stopping…".into();
                }
            } else {
                ui.add_space(8.0);
                ui.label(RichText::new("Please keep Deox open.").weak());
            }
        });
    }

    fn start_screen(&mut self, ui: &mut egui::Ui) {
        struct Place {
            title: String,
            caption: &'static str,
            /// The folder to scan; `None` for the quick scan.
            root: Option<String>,
            space: Option<(u64, u64)>,
        }
        let mut places = vec![Place { title: "Quick scan".into(), caption: QUICK_CAPTION, root: None, space: None }];
        if let Some(home) = std::env::var_os("USERPROFILE").filter(|h| PathBuf::from(h).is_dir()) {
            let home = Some(PathBuf::from(home).display().to_string());
            places.push(Place { title: "Your user folder".into(), caption: "A good place to start", root: home, space: None });
        }
        for (root, total, free) in &self.drive_space {
            places.push(Place {
                title: root.trim_end_matches('\\').into(),
                caption: "Whole drive",
                root: Some(root.clone()),
                space: Some((total.saturating_sub(*free), *total)),
            });
        }
        let mut chosen = None;
        let top = ((ui.available_height() - 500.0) / 2.0).max(24.0);
        ui.add_space(top);
        ui.horizontal(|ui| {
            let available = ui.available_width();
            let column = START_COLUMN.min(available);
            ui.add_space(((available - column) / 2.0).max(0.0));
            ui.vertical(|ui| {
                ui.set_width(column);
                ui.label(RichText::new("Find what is taking space").size(32.0));
                ui.add_space(4.0);
                ui.label(RichText::new("Choose where to look. Nothing is removed without your confirmation.").weak());
                ui.add_space(24.0);
                ui.spacing_mut().item_spacing = egui::vec2(16.0, 16.0);
                let card_width = ((column - 16.0) / 2.0).floor();
                // Rows of two, made here: egui cannot wrap boxes whose size it learns by drawing them.
                for row in places.chunks(2) {
                    ui.horizontal(|ui| {
                        for Place { title, caption, root, space } in row {
                            let frame = egui::Frame::group(ui.style()).inner_margin(14.0).fill(ui.visuals().faint_bg_color).show(ui, |ui| {
                                ui.set_width(card_width - 30.0);
                                ui.set_min_height(86.0);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 4.0;
                                    ui.label(RichText::new(title).size(22.0));
                                    ui.label(RichText::new(*caption).weak());
                                    if let Some((used, total)) = space {
                                        ui.add_space(6.0);
                                        let (bar, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 8.0), egui::Sense::hover());
                                        let colors = &ui.visuals().widgets;
                                        ui.painter().rect_filled(bar, 2.0, colors.noninteractive.bg_stroke.color);
                                        let width = bar.width() * *used as f32 / (*total).max(1) as f32;
                                        let fill = egui::Rect::from_min_size(bar.min, egui::vec2(width, bar.height()));
                                        ui.painter().rect_filled(fill, 2.0, colors.noninteractive.fg_stroke.color.gamma_multiply(0.6));
                                        ui.label(RichText::new(format!("{} used of {}", human(*used), human(*total))).weak());
                                    } else {
                                        ui.add_space(6.0);
                                        let detail = root.as_deref().unwrap_or("A few seconds, without duplicates");
                                        ui.add(egui::Label::new(RichText::new(detail).monospace().small().weak()).truncate());
                                    }
                                });
                            });
                            let rect = frame.response.rect;
                            let click = ui.interact(rect, ui.scope_id().with(("place", title)), egui::Sense::click());
                            let name = if root.is_some() { format!("Scan {title}") } else { "Start a quick scan".into() };
                            click.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
                            if click.hovered() {
                                let stroke = egui::Stroke::new(1.5, ui.visuals().selection.stroke.color);
                                ui.painter().rect_stroke(rect, 6.0, stroke, egui::StrokeKind::Inside);
                            }
                            if click.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                chosen = Some(root.clone());
                            }
                        }
                    });
                }
                ui.add_space(20.0);
                legend_line(ui);
                if !self.status.is_empty() {
                    ui.add_space(12.0);
                    ui.label(&self.status);
                }
            });
        });
        match chosen {
            Some(Some(root)) => {
                self.root = root;
                self.start_scan();
            }
            Some(None) => self.start_quick_scan(),
            None => {}
        }
    }

    fn results_screen(&mut self, ui: &mut egui::Ui) {
        let Some(results) = &self.results else { return };
        let (count, size) = removable(&results.report);
        let has_tree = results.tree().is_some();
        // The count of selected items stays in view, also while they are picked in the explorer.
        let cleanup = format!("Cleanup ({count} · {} · {} selected)", human(size), self.selected.len());
        ui.horizontal(|ui| {
            ui.add_enabled_ui(has_tree, |ui| {
                ui.selectable_value(&mut self.tab, Tab::Explorer, RichText::new("Disk Explorer").size(16.0));
            })
            .response
            .on_disabled_hover_text("The explorer needs a scan of a folder or drive.");
            ui.selectable_value(&mut self.tab, Tab::Cleanup, RichText::new(cleanup).size(16.0));
        });
        ui.separator();
        match self.tab {
            Tab::Explorer => self.explorer_tab(ui),
            Tab::Cleanup => self.cleanup_tab(ui),
        }
    }

    /// The directory tree above the map. Selecting in one shows the same place in the other.
    fn explorer_tab(&mut self, ui: &mut egui::Ui) {
        let Some(results) = &self.results else { return };
        let Some(Scanned { index, tree }) = &results.scanned else { return };
        // Whatever moved the map (a click in it, its buttons, a double-click in Cleanup), the tree follows.
        self.directory.follow((self.map.folder, self.map.picked), index, tree);
        scan_notes(ui, results);
        ui.add_space(4.0);

        let available = ui.available_height();
        let (mut chosen, mut menu) = (None, None);
        let mut pointed_out = false;
        egui::Panel::top("directory_panel")
            .resizable(true)
            .default_size(available * 0.42)
            .size_range(80.0..=(available - MAP_ROOM).max(80.0))
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let width = ui.available_width();
                let gap = egui::Margin { left: 8, ..egui::Margin::ZERO };
                egui::Panel::right("extension_panel")
                    .resizable(true)
                    .default_size(width * 0.3)
                    .size_range(LIST_WIDTH..=(width * 0.45).max(LIST_WIDTH))
                    .frame(egui::Frame::NONE.inner_margin(gap))
                    .show(ui, |ui| pointed_out = extensions::view(ui, tree, &mut self.file_types));
                (chosen, menu) = tree::view(ui, index, tree, &mut self.directory);
            });
        if pointed_out {
            self.map.coloring = Coloring::FileTypes;
        }
        if let Some(entry) = chosen {
            let (folder, pick) = match entry {
                Entry::Folder(id) => (id, None),
                Entry::File(position) => {
                    let file = &index.files[position];
                    let folder = file.dir as usize;
                    let listed = tree.file_index(folder, &file.name);
                    (folder, Some(listed.map_or(Pick::Rest(folder), |index| Pick::File { folder, index })))
                }
            };
            self.map.open(folder, ui.input(|i| i.time), None);
            self.map.picked = pick;
            self.directory.moved_map((folder, pick));
        }

        ui.add_space(6.0);
        let dark = ui.visuals().dark_mode;
        let action = map::map_view(ui, tree, &mut self.map, dark, &results.report, &self.selected, &self.file_types);
        // The tree catches up with a click in the map on the next frame.
        self.directory.repaint_if_behind((self.map.folder, self.map.picked), ui.ctx());
        if let Some(action) = menu.or(action) {
            self.apply_action(action);
        }
    }

    fn cleanup_tab(&mut self, ui: &mut egui::Ui) {
        let Some(results) = &self.results else { return };
        let (removable_count, removable_size) = removable(&results.report);
        if removable_count == 0 {
            ui.label(format!(
                "Scanned {} files. Nothing in system folders such as Windows and Program Files is ever suggested.",
                results.files
            ));
            ui.add_space(8.0);
            ui.label("Nothing to clean up here. Try another folder or a whole drive.");
        } else {
            let by = |level| results.report.findings.iter().filter(|f| f.confidence == level).map(|f| f.size).sum::<u64>();
            let selected_size: u64 = self.selected.iter().filter_map(|i| results.report.findings.get(*i)).map(|f| f.size).sum();
            ui.horizontal(|ui| {
                ui.label(RichText::new(human(selected_size)).size(34.0).strong());
                ui.vertical(|ui| {
                    ui.add_space(4.0);
                    ui.label(RichText::new("selected for the Recycle Bin").strong());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{} selected.", items(self.selected.len()))).weak());
                        if ui.small_button("Select all Safe").clicked() {
                            self.selected = results
                                .report
                                .findings
                                .iter()
                                .enumerate()
                                .filter(|(_, f)| f.confidence == Confidence::Safe)
                                .map(|(i, _)| i)
                                .collect();
                        }
                        if ui.small_button("Clear").clicked() {
                            self.selected.clear();
                        }
                    });
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    ui.vertical(|ui| {
                        let none_selected = self.selected.is_empty();
                        let label = "Move to Recycle Bin…";
                        let primary = egui::Button::new(RichText::new(label).size(16.0).strong().color(Color32::WHITE))
                            .fill(ui.visuals().selection.bg_fill)
                            .min_size(egui::vec2(220.0, 38.0));
                        let button = ui.add_enabled(!none_selected, primary);
                        if none_selected {
                            button.clone().on_disabled_hover_text("Select at least one item first.");
                        }
                        if button.clicked() {
                            self.confirm_delete = true;
                        }
                        ui.checkbox(&mut self.dry_run, RichText::new("Preview only: nothing is moved").weak())
                            .on_hover_text("Runs every check and reports what would happen. Nothing is moved.");
                    });
                });
            });
            if let Some(tree) = results.tree() {
                let elapsed = ui.input(|i| i.time) - self.reveal_start;
                let progress = (elapsed / REVEAL_SECS).clamp(0.0, 1.0) as f32;
                if progress < 1.0 {
                    ui.ctx().request_repaint();
                }
                let eased = 1.0 - (1.0 - progress).powi(3);
                reclaim_strip(ui, by(Confidence::Safe), by(Confidence::Review), tree.node(FolderTree::ROOT).size, eased);
            }
        }
        ui.separator();
        if removable_count > 0 {
            scan_notes(ui, results);
        }
        self.results_list(ui, removable_size);
    }

    fn results_list(&mut self, ui: &mut egui::Ui, removable_size: u64) {
        ui.add_space(4.0);

        let mut filter_changed = false;
        ui.horizontal(|ui| {
            ui.label("Filter:");
            let field = ui
                .add(egui::TextEdit::singleline(&mut self.filter).desired_width(240.0).hint_text("name or path"))
                .on_hover_text("Ctrl+A selects everything shown, except installed programs.");
            filter_changed = field.changed();
            if !self.filter.trim().is_empty() {
                let shown = self.visible.iter().filter(|v| **v).count();
                ui.label(RichText::new(format!("{shown} match")).weak());
            }
            if !self.filter.is_empty() && ui.button("Clear").clicked() {
                self.filter.clear();
                filter_changed = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Rules").on_hover_text("Choose which cleanup rules to use.").clicked() {
                    self.open_rules();
                }
                let references = self.references.paths().len();
                let label = if references == 0 { "Reference folders".into() } else { format!("Reference folders ({references})") };
                if ui.button(label).on_hover_text("Folders whose copies are always the ones kept.").clicked() {
                    self.show_references = true;
                }
                let ignored = self.ignored.paths().len();
                if ignored > 0 && ui.button(format!("Ignored paths ({ignored})")).clicked() {
                    self.show_ignored = true;
                }
            });
        });
        let select_visible = ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::A)) && !ui.ctx().egui_wants_keyboard_input();
        if self.rows.is_empty() && !self.filter.trim().is_empty() {
            ui.add_space(8.0);
            ui.label(format!("Nothing matches \"{}\".", self.filter.trim()));
        }

        let row_height = ui.text_style_height(&egui::TextStyle::Body).max(ui.spacing().interact_size.y) + ui.spacing().item_spacing.y;
        let row_pitch = row_height + ui.spacing().item_spacing.y;
        let (key_action, key_enter) = self.list_keys(ui, row_pitch);
        let Some(results) = &self.results else { return };
        let cursor = self.cursor_row;
        let dark = ui.visuals().dark_mode;
        let mut toggled = None;
        let mut category_select: Option<(Category, bool)> = None;
        let mut uninstall = None;
        let mut locate: Option<PathBuf> = None;
        // The paths of the selected items, gathered when a kept copy is on screen.
        let mut going: Option<HashSet<&std::path::Path>> = None;
        let mut action = None;
        let mut clicked_row: Option<usize> = None;
        let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if let Some(y) = self.scroll_to.take() {
            area = area.vertical_scroll_offset(y);
        }
        let output = area.show_rows(ui, row_height, self.rows.len(), |ui, range| {
            for (pos, row) in (range.start..).zip(&self.rows[range]) {
                let highlight = ui.painter().add(egui::Shape::Noop);
                let row_top = ui.cursor().min.y;
                match row {
                    Row::Header { category, total, count } => {
                        let (chosen, total_selectable) = selectable(&results.report, &self.visible, Some(*category))
                            .fold((0, 0), |(c, t), i| (c + usize::from(self.selected.contains(&i)), t + 1));
                        ui.horizontal(|ui| {
                            ui.set_min_height(row_height);
                            if total_selectable > 0 {
                                let mut on = chosen == total_selectable;
                                let partial = chosen > 0 && chosen < total_selectable;
                                let check = ui.add(egui::Checkbox::new(&mut on, "").indeterminate(partial));
                                name_checkbox(&check, on, &format!("Select all in {}", category_name(*category)));
                                if check.changed() {
                                    category_select = Some((*category, on));
                                }
                                check.on_hover_text("Select or clear every item in this group");
                            } else {
                                ui.add_space(CHECK_W);
                            }
                            let open = !self.collapsed.contains(category);
                            let icon = disclosure_icon(ui, open);
                            let label = ui.add(egui::Button::new(RichText::new(category_name(*category)).size(16.0)).frame(false));
                            if icon.clicked() || label.clicked() {
                                toggled = Some(*category);
                            }
                            ui.label(RichText::new(items(*count)).weak());
                            ui.label(RichText::new(human(*total)).monospace());
                            if total_selectable > 0 {
                                share_bar(ui, *total, removable_size.max(1));
                            }
                            if *category == Category::Duplicate {
                                ui.menu_button("Keep…", |ui| {
                                    ui.label(RichText::new("In every group, keep").weak());
                                    for (keep, name) in [
                                        (Keep::Oldest, "The oldest copy"),
                                        (Keep::Newest, "The newest copy"),
                                        (Keep::ShortestPath, "The shortest path"),
                                    ] {
                                        if ui.button(name).clicked() {
                                            action = Some(Action::KeepBy(keep));
                                            ui.close();
                                        }
                                    }
                                });
                            }
                        });
                    }
                    Row::Kept { first, copies } => {
                        let finding = &results.report.findings[*first];
                        let Some(kept) = &finding.kept else { continue };
                        let (name, parent) = name_and_folder(&kept.path);
                        let going = going.get_or_insert_with(|| {
                            self.selected.iter().filter_map(|i| results.report.findings.get(*i)).map(|f| f.path.as_path()).collect()
                        });
                        let at_risk = kept.path.ancestors().any(|path| going.contains(path));
                        let can_locate = results.tree().is_some();
                        let row_rect = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(ui.available_width(), row_height));
                        let row = ui.interact(row_rect, ui.auto_id_with(("row", pos)), egui::Sense::click());
                        ui.horizontal(|ui| {
                            ui.add_space(ITEM_INDENT);
                            // No checkbox, as this copy is not on offer: the word takes its column as well.
                            let width = CHECK_W + ui.spacing().item_spacing.x + TAG_W;
                            cell(ui, width, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.label(RichText::new("Kept").strong().color(ui.visuals().selection.stroke.color));
                            });
                            cell(ui, SIZE_W, egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(human(finding.size)).monospace());
                            });
                            let note = if at_risk {
                                let color = confidence_tag(Confidence::Review, dark).1;
                                RichText::new("Also selected, so its copies will be skipped").color(color)
                            } else if *copies == 1 {
                                RichText::new("1 spare copy")
                            } else {
                                RichText::new(format!("{copies} spare copies"))
                            };
                            // Measured first, so that a long name is cut short instead of pushing the note away.
                            let extend = Some(egui::TextWrapMode::Extend);
                            let note = egui::WidgetText::from(note).into_galley(ui, extend, f32::INFINITY, egui::TextStyle::Body);
                            let room = ui.available_width() - note.size().x - ui.spacing().item_spacing.x;
                            ui.scope(|ui| {
                                ui.set_max_width(room.max(0.0));
                                ui.add(egui::Label::new(RichText::new(name).strong()).truncate().selectable(false));
                            });
                            ui.add(egui::Label::new(note).selectable(false));
                            ui.add(egui::Label::new(RichText::new(parent).weak()).truncate().selectable(false));
                        });
                        if row.clicked() || row.secondary_clicked() {
                            clicked_row = Some(pos);
                        }
                        if can_locate && row.double_clicked() {
                            locate = Some(kept.path.clone());
                        }
                        row.context_menu(|ui| {
                            if can_locate && ui.button("Show in Disk Explorer").clicked() {
                                locate = Some(kept.path.clone());
                                ui.close();
                            }
                            let chosen = actions::location_buttons(ui, &kept.path);
                            if let Some(chosen) = actions::reference_button(ui, &kept.path).or(chosen) {
                                action = Some(chosen);
                                ui.close();
                            }
                        });
                        let mut hover = format!("{}\nThis copy stays. The files under it are identical to it.", kept.path.display());
                        hover.push_str("\nRight-click one of them to keep it instead.");
                        if at_risk {
                            hover.push_str("\nIt is also selected for removal, so these copies will be skipped.");
                        }
                        if can_locate {
                            hover.push_str("\nDouble-click to show in Disk Explorer.");
                        }
                        row.on_hover_text(hover);
                    }
                    Row::Item(i) => {
                        let finding = &results.report.findings[*i];
                        let (name, parent) = if finding.path.as_os_str().is_empty() {
                            (finding.rule.clone(), String::new())
                        } else {
                            name_and_folder(&finding.path)
                        };
                        let full_path = finding.path.display().to_string();
                        let can_locate = results.tree().is_some() && !full_path.is_empty();
                        // The whole row is the click target. It is registered before its content, so the checkbox
                        // and buttons on top of it keep their own clicks.
                        let row_rect = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(ui.available_width(), row_height));
                        let row = ui.interact(row_rect, ui.auto_id_with(("row", pos)), egui::Sense::click());
                        ui.horizontal(|ui| {
                            // Spare copies sit one step further in than the copy they duplicate.
                            ui.add_space(if finding.kept.is_some() { 2.0 * ITEM_INDENT } else { ITEM_INDENT });
                            cell(ui, CHECK_W, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                if finding.confidence != Confidence::Info {
                                    let mut on = self.selected.contains(i);
                                    let check = ui.checkbox(&mut on, "");
                                    name_checkbox(&check, on, &format!("{name} ({})", human(finding.size)));
                                    if check.changed() {
                                        if on {
                                            self.selected.insert(*i);
                                        } else {
                                            self.selected.remove(i);
                                        }
                                    }
                                }
                            });
                            let (tag, color, meaning) = confidence_tag(finding.confidence, dark);
                            cell(ui, TAG_W, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                level_glyph(ui, finding.confidence, color);
                                ui.label(RichText::new(tag).strong()).on_hover_text(meaning);
                            });
                            cell(ui, SIZE_W, egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(human(finding.size)).monospace());
                            });
                            ui.add(egui::Label::new(RichText::new(name).strong()).truncate().selectable(false));
                            if !parent.is_empty() {
                                ui.add(egui::Label::new(RichText::new(parent).weak()).truncate().selectable(false));
                            }
                            if finding.confidence == Confidence::Info && finding.uninstall.is_some() && ui.button("Uninstall…").clicked() {
                                uninstall = Some(*i);
                            }
                        });
                        // The reason sits on hover so every row stays one line.
                        let mut hover = if full_path.is_empty() { finding.reason.clone() } else { format!("{full_path}\n{}", finding.reason) };
                        if can_locate {
                            hover.push_str("\nDouble-click to show in Disk Explorer.");
                        }
                        if row.clicked() || row.secondary_clicked() {
                            clicked_row = Some(pos);
                        }
                        if can_locate && row.double_clicked() {
                            locate = Some(finding.path.clone());
                        }
                        // Installed programs have no path to act on.
                        if !full_path.is_empty() {
                            row.context_menu(|ui| {
                                if can_locate && ui.button("Show in Disk Explorer").clicked() {
                                    locate = Some(finding.path.clone());
                                    ui.close();
                                }
                                let mut chosen = actions::location_buttons(ui, &finding.path);
                                chosen = actions::ignore_button(ui, &finding.path).or(chosen);
                                if finding.kept.is_some() {
                                    ui.separator();
                                    if ui.button("Keep this copy instead").clicked() {
                                        chosen = Some(Action::KeepThis(finding.path.clone()));
                                    }
                                    chosen = actions::reference_button(ui, &finding.path).or(chosen);
                                }
                                if chosen.is_some() {
                                    action = chosen;
                                    ui.close();
                                }
                            });
                        }
                        let row = if can_locate { row.on_hover_cursor(egui::CursorIcon::PointingHand) } else { row };
                        row.on_hover_text(hover);
                    }
                }
                let rect = egui::Rect::from_min_max(egui::pos2(ui.max_rect().left(), row_top), egui::pos2(ui.max_rect().right(), ui.cursor().min.y));
                let tint = if cursor == Some(pos) {
                    Some(ui.visuals().selection.bg_fill.gamma_multiply(0.45))
                } else if ui.rect_contains_pointer(rect) {
                    Some(ui.visuals().widgets.hovered.bg_fill.gamma_multiply(0.7))
                } else {
                    None
                };
                if let Some(tint) = tint {
                    ui.painter().set(highlight, egui::Shape::rect_filled(rect, 3.0, tint));
                }
            }
        });
        self.scroll_state = (output.state.clamped_offset().y, output.inner_rect.height());
        if let Some(pos) = key_action {
            match self.rows.get(pos) {
                Some(Row::Item(i)) if results.report.findings[*i].confidence != Confidence::Info => {
                    if !self.selected.remove(i) {
                        self.selected.insert(*i);
                    }
                }
                Some(Row::Header { category, .. }) => {
                    if key_enter {
                        toggled = Some(*category);
                    } else {
                        let (chosen, total) = selectable(&results.report, &self.visible, Some(*category))
                            .fold((0, 0), |(c, t), i| (c + usize::from(self.selected.contains(&i)), t + 1));
                        if total > 0 {
                            category_select = Some((*category, chosen < total));
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some((category, on)) = category_select {
            for i in selectable(&results.report, &self.visible, Some(category)) {
                if on {
                    self.selected.insert(i);
                } else {
                    self.selected.remove(&i);
                }
            }
        }
        if select_visible {
            self.selected.extend(selectable(&results.report, &self.visible, None));
        }
        if clicked_row.is_some() {
            self.cursor_row = clicked_row;
        }
        if let Some(path) = locate {
            self.show_on_map(&path);
        }
        if let Some(action) = action {
            self.apply_action(action);
        }
        if filter_changed {
            self.rebuild_rows();
        }
        if let Some(category) = toggled {
            if !self.collapsed.remove(&category) {
                self.collapsed.insert(category);
            }
            self.rebuild_rows();
        }
        if uninstall.is_some() {
            self.pending_uninstall = uninstall;
        }
    }

    /// Moves the keyboard cursor across rows and reports Space/Enter on the current row.
    fn list_keys(&mut self, ui: &egui::Ui, row_pitch: f32) -> (Option<usize>, bool) {
        if self.modal_open() {
            return (None, false);
        }
        if let Some(id) = ui.memory(|m| m.focused()) {
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                ui.memory_mut(|m| m.surrender_focus(id));
            }
            return (None, false);
        }
        if ui.ctx().egui_wants_keyboard_input() || self.rows.is_empty() {
            return (None, false);
        }
        let none = egui::Modifiers::NONE;
        let (down, up, home, end, space, enter) = ui.input_mut(|i| {
            (
                i.consume_key(none, egui::Key::ArrowDown),
                i.consume_key(none, egui::Key::ArrowUp),
                i.consume_key(none, egui::Key::Home),
                i.consume_key(none, egui::Key::End),
                i.consume_key(none, egui::Key::Space),
                i.consume_key(none, egui::Key::Enter),
            )
        });
        let last = self.rows.len() - 1;
        let current = self.cursor_row;
        let moved_to = if down {
            Some(current.map_or(0, |c| (c + 1).min(last)))
        } else if up {
            Some(current.map_or(0, |c| c.saturating_sub(1)))
        } else if home {
            Some(0)
        } else if end {
            Some(last)
        } else {
            None
        };
        if let Some(target) = moved_to {
            self.cursor_row = Some(target);
            let (offset, height) = self.scroll_state;
            let top = target as f32 * row_pitch;
            if top < offset {
                self.scroll_to = Some(top);
            } else if top + row_pitch > offset + height {
                self.scroll_to = Some(top + row_pitch - height);
            }
        }
        if (space || enter) && current.is_some() {
            (current, enter)
        } else {
            (None, false)
        }
    }

    /// Opens the folder that holds `path` in the map and points out the rectangle it is: its own folder,
    /// its file, or the small files of the folder when it is not listed one by one.
    fn show_on_map(&mut self, path: &std::path::Path) {
        let Some(tree) = self.results.as_ref().and_then(Results::tree) else { return };
        let (found, exact) = tree.locate(path);
        let (folder, pick) = if exact {
            let own = found != FolderTree::ROOT;
            (if own { tree.node(found).parent.unwrap_or(found) } else { found }, own.then_some(Pick::Folder(found)))
        } else {
            let listed = path.file_name().and_then(|name| tree.file_index(found, name));
            (found, Some(listed.map_or(Pick::Rest(found), |index| Pick::File { folder: found, index })))
        };
        let now = self.ctx.input(|i| i.time);
        self.map.open(folder, now, None);
        self.map.picked = pick;
        self.tab = Tab::Explorer;
    }

    fn apply_action(&mut self, action: Action) {
        self.ctx.request_repaint();
        match action {
            Action::OpenInExplorer(path) => {
                if let Err(e) = actions::open_in_explorer(&path) {
                    self.error = Some(format!("Explorer could not show \"{}\": {e}", path.display()));
                }
            }
            Action::CopyPath(path) => self.ctx.copy_text(path.display().to_string()),
            Action::Ignore(path) => self.ignore(&path),
            Action::KeepThis(path) => self.change_kept(|findings| keep_this(findings, &path)),
            Action::KeepBy(keep) => self.change_kept(|findings| keep_by(findings, keep)),
            Action::AddReference(folder) => self.add_reference(&folder),
            Action::ShowInCleanup(path) => {
                self.filter = path;
                self.tab = Tab::Cleanup;
                self.rebuild_rows();
            }
            Action::SelectSafe(path) => {
                let Some(results) = &self.results else { return };
                for (i, f) in results.report.findings.iter().enumerate() {
                    if f.confidence == Confidence::Safe && f.path.starts_with(&path) {
                        self.selected.insert(i);
                    }
                }
            }
            Action::ClearHere(path) => {
                let Some(results) = &self.results else { return };
                self.selected.retain(|i| !results.report.findings.get(*i).is_some_and(|f| f.path.starts_with(&path)));
            }
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if self.confirm_delete {
            self.confirm_delete_dialog(ctx, escape);
        }
        self.delete_report_dialog(ctx, escape);
        self.uninstall_dialog(ctx, escape);
        if self.show_ignored {
            self.ignored_dialog(ctx, escape);
        }
        if self.show_references {
            self.references_dialog(ctx, escape);
        }
        let choice = self.rules_dialog.as_ref().and_then(|dialog| dialog.show(ctx));
        match choice {
            Some(Choice::Switch(rule, off)) => self.switch_rule(&rule, off),
            Some(Choice::Close) => self.rules_dialog = None,
            None if escape => self.rules_dialog = None,
            None => {}
        }
        match self.history.as_ref().and_then(|dialog| dialog.show(ctx)) {
            Some(HistoryChoice::ShowLog(log)) => self.apply_action(Action::OpenInExplorer(log)),
            Some(HistoryChoice::EmptyBin) => {
                self.history = None;
                self.ask_to_empty();
            }
            Some(HistoryChoice::Close) => self.history = None,
            None if escape => self.history = None,
            None => {}
        }
        self.confirm_empty_dialog(ctx, escape);
        if self.notice.as_deref().is_some_and(|notice| message_dialog(ctx, "Recycle Bin", notice, escape)) {
            self.notice = None;
        }
        if self.error.as_deref().is_some_and(|error| message_dialog(ctx, "Couldn't complete that", error, escape)) {
            self.error = None;
        }
    }

    fn confirm_empty_dialog(&mut self, ctx: &egui::Context, escape: bool) {
        let Some(found) = self.confirm_empty else { return };
        let (mut empty, mut cancel) = (false, false);
        let window = egui::Window::new("Empty the Recycle Bin?").collapsible(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]);
        window.show(ctx, |ui| {
            ui.set_width(dialog_width(ctx, 560.0));
            ui.label(format!(
                "Everything in your Recycle Bin, on all drives, will be deleted for good: {} ({}).",
                items(found.items as usize),
                human(found.bytes)
            ));
            ui.label("That includes what you or other programs put there, not only what Deox moved.");
            ui.label(RichText::new("This cannot be undone.").strong());
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                empty = ui.button("Delete permanently").clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
        if empty {
            self.confirm_empty = None;
            self.begin_empty();
        } else if cancel || escape {
            self.confirm_empty = None;
        }
    }

    fn ignored_dialog(&mut self, ctx: &egui::Context, escape: bool) {
        let window = ListWindow {
            title: "Ignored paths",
            about: "Nothing at or below these paths is suggested, and neither is a folder that holds one.",
            undo: "Scan again to see suggestions for a path you stop ignoring.",
            remove: "Stop ignoring",
            empty: "No path is ignored.",
            add: None,
        };
        match window.show(ctx, self.ignored.paths(), escape) {
            Some(ListChoice::Remove(path)) => {
                self.change_ignored(|list| {
                    list.remove(&path);
                    Ok(())
                });
            }
            Some(ListChoice::Close) => self.show_ignored = false,
            Some(ListChoice::Add) | None => {}
        }
    }

    fn references_dialog(&mut self, ctx: &egui::Context, escape: bool) {
        let window = ListWindow {
            title: "Reference folders",
            about: "Nothing in these folders is suggested, and among duplicates their copy is the one kept.",
            undo: "Scan again after removing a folder.",
            remove: "Remove",
            empty: "No reference folder yet.",
            add: Some("Add folder…"),
        };
        match window.show(ctx, self.references.paths(), escape) {
            Some(ListChoice::Add) => {
                if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                    self.add_reference(&folder);
                }
            }
            Some(ListChoice::Remove(path)) => {
                let changed = change_list(self.reference_file.as_deref(), |list| {
                    list.remove(&path);
                    Ok(())
                });
                match changed {
                    Ok(list) => self.references = list,
                    Err(e) => self.error = Some(format!("{e:#}")),
                }
            }
            Some(ListChoice::Close) => self.show_references = false,
            None => {}
        }
    }

    fn confirm_delete_dialog(&mut self, ctx: &egui::Context, escape: bool) {
        let mut summary: Vec<(Category, usize, u64)> = Vec::new();
        let mut total = 0;
        let mut count = 0;
        if let Some(results) = &self.results {
            for f in self.selected.iter().filter_map(|i| results.report.findings.get(*i)) {
                total += f.size;
                count += 1;
                match summary.iter_mut().find(|(c, _, _)| *c == f.category) {
                    Some(row) => {
                        row.1 += 1;
                        row.2 += f.size;
                    }
                    None => summary.push((f.category, 1, f.size)),
                }
            }
        }
        summary.sort_by_key(|(_, _, size)| std::cmp::Reverse(*size));
        let mut run = false;
        let mut cancel = false;
        let title = if self.dry_run { "Check before moving" } else { "Move to Recycle Bin?" };
        egui::Window::new(title).collapsible(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_width(dialog_width(ctx, 640.0));
            ui.label(format!("{} ({}) will be moved to the Recycle Bin. You can restore them from there.", items(count), human(total)));
            ui.label("Anything that changed since the scan, or sits in a protected location, is skipped.");
            ui.add_space(6.0);
            for (category, n, size) in &summary {
                ui.horizontal(|ui| {
                    cell(ui, SIZE_W, egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(human(*size)).monospace());
                    });
                    ui.label(format!("{}  ·  {}", category_name(*category), items(*n)));
                });
            }
            ui.add_space(6.0);
            egui::CollapsingHeader::new("Show every item").show(ui, |ui| {
                let Some(results) = &self.results else { return };
                let mut indices: Vec<usize> = self.selected.iter().copied().collect();
                indices.sort_unstable();
                egui::ScrollArea::vertical().max_height(260.0).show_rows(ui, 18.0, indices.len(), |ui, range| {
                    for f in indices[range].iter().filter_map(|i| results.report.findings.get(*i)) {
                        ui.add(egui::Label::new(format!("{:>10}  {}", human(f.size), f.path.display())).truncate());
                    }
                });
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(if self.dry_run { "Preview only is on: nothing will be moved." } else { "Move for real is on." }).weak(),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let label = if self.dry_run { "Check items".to_string() } else { format!("Move {} to Recycle Bin", items(count)) };
                run = ui.button(label).clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
        if run {
            self.confirm_delete = false;
            self.begin_delete(self.selected_findings(), self.dry_run);
        } else if cancel || escape {
            self.confirm_delete = false;
        }
    }

    fn delete_report_dialog(&mut self, ctx: &egui::Context, escape: bool) {
        let Some((report, dry_run)) = &self.last_delete else { return };
        let mut close = false;
        let mut move_now = false;
        let mut empty = false;
        egui::Window::new(if *dry_run { "Check complete" } else { "Moved to Recycle Bin" })
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(dialog_width(ctx, 640.0));
                let count = |o: fn(&Outcome) -> bool| report.entries.iter().filter(|e| o(&e.outcome)).count();
                let ready = count(|o| *o == Outcome::WouldDelete);
                if *dry_run {
                    ui.label(format!("{} can be moved. Nothing was changed.", items(ready)));
                } else {
                    ui.label(format!(
                        "{} moved to the Recycle Bin. Empty the Recycle Bin to free {}.",
                        items(count(|o| *o == Outcome::Deleted)),
                        human(report.freed_bytes())
                    ));
                }
                if report.cancelled {
                    ui.label(format!("Stopped early. {} left exactly as they were.", items(report.not_attempted)));
                }
                let problems: Vec<_> =
                    report.entries.iter().filter(|e| e.outcome != Outcome::Deleted && e.outcome != Outcome::WouldDelete).collect();
                if !problems.is_empty() {
                    ui.add_space(6.0);
                    ui.label(format!("{} skipped:", items(problems.len())));
                    if problems.iter().any(|e| matches!(e.outcome, Outcome::Failed(_))) {
                        ui.label(RichText::new("Windows refused some items, usually because a program is using them. Close browsers, chat apps and editors, then scan and try again.").weak());
                    }
                    egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                        let mut shown: Vec<_> = problems.iter().take(MAX_LISTED_SKIPS).collect();
                        shown.sort_by_key(|e| describe(&e.outcome));
                        let mut current = String::new();
                        for e in shown {
                            let reason = describe(&e.outcome);
                            if reason != current {
                                let count = problems.iter().filter(|p| describe(&p.outcome) == reason).count();
                                ui.add_space(6.0);
                                let heading = ui.add(egui::Label::new(RichText::new(format!("{reason}, {}", items(count))).strong()));
                                if let Outcome::Failed(why) = &e.outcome {
                                    heading.on_hover_text(why);
                                }
                                current = reason;
                            }
                            ui.add(egui::Label::new(RichText::new(e.path.display().to_string()).weak().small()).wrap());
                        }
                        if problems.len() > MAX_LISTED_SKIPS {
                            // A preview is not recorded, so only a real move can be looked up later.
                            let elsewhere = if *dry_run { "" } else { " History lists all of them." };
                            ui.label(format!("…and {} more.{elsewhere}", items(problems.len() - MAX_LISTED_SKIPS)));
                        }
                    });
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if *dry_run && ready > 0 {
                        move_now = ui.button(format!("Move {} to Recycle Bin", items(ready))).clicked();
                    }
                    close = ui.button(if *dry_run && ready > 0 { "Not now" } else { "Close" }).clicked();
                    if !*dry_run && count(|o| *o == Outcome::Deleted) > 0 {
                        empty = ui.button("Empty Recycle Bin…").clicked();
                    }
                });
            });
        if move_now {
            self.last_delete = None;
            self.dry_run = false;
            self.begin_delete(self.selected_findings(), false);
        } else if empty {
            self.last_delete = None;
            self.ask_to_empty();
        } else if close || escape {
            self.last_delete = None;
        }
    }

    fn uninstall_dialog(&mut self, ctx: &egui::Context, escape: bool) {
        let Some(i) = self.pending_uninstall else { return };
        let finding = self.results.as_ref().and_then(|r| r.report.findings.get(i)).cloned();
        let mut done = finding.is_none();
        if let Some(finding) = finding {
            egui::Window::new("Open uninstaller").collapsible(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                ui.set_width(dialog_width(ctx, 520.0));
                ui.label(&finding.reason);
                ui.label("Deox only starts the program's own uninstaller. It removes nothing itself.");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Open uninstaller").clicked() {
                        if let Err(e) = launch_uninstaller(&finding) {
                            self.error = Some(format!("{e:#}"));
                        }
                        done = true;
                    }
                    if ui.button("Cancel").clicked() {
                        done = true;
                    }
                });
            });
        }
        if done || escape {
            self.pending_uninstall = None;
        }
    }

}

/// The window for one of the user's lists of paths: each entry can be taken back.
struct ListWindow {
    title: &'static str,
    /// What the list does, and when a change to it shows.
    about: &'static str,
    undo: &'static str,
    /// The button beside each entry.
    remove: &'static str,
    empty: &'static str,
    /// The button that adds an entry, for a list that can be added to here.
    add: Option<&'static str>,
}

/// What the user did in a [`ListWindow`].
enum ListChoice {
    Add,
    Remove(PathBuf),
    Close,
}

impl ListWindow {
    fn show(&self, ctx: &egui::Context, paths: &[PathBuf], escape: bool) -> Option<ListChoice> {
        let mut choice = None;
        egui::Window::new(self.title).collapsible(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_width(dialog_width(ctx, 640.0));
            ui.label(self.about);
            ui.label(RichText::new(self.undo).weak());
            ui.add_space(6.0);
            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                for path in paths {
                    ui.horizontal(|ui| {
                        // The button comes first so that a long path cannot push it out of the window.
                        if ui.button(self.remove).clicked() {
                            choice = Some(ListChoice::Remove(path.clone()));
                        }
                        let text = path.display().to_string();
                        ui.add(egui::Label::new(&text).truncate()).on_hover_text(text);
                    });
                }
                if paths.is_empty() {
                    ui.label(self.empty);
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if self.add.is_some_and(|add| ui.button(add).clicked()) {
                    choice = Some(ListChoice::Add);
                }
                if ui.button("Close").clicked() {
                    choice = Some(ListChoice::Close);
                }
            });
        });
        choice.or(escape.then_some(ListChoice::Close))
    }
}

/// Applies `change` to the list in `file`. The file is read again first, so a list that cannot
/// be read is never overwritten.
fn change_list(
    file: Option<&std::path::Path>,
    change: impl FnOnce(&mut PathList) -> anyhow::Result<()>,
) -> anyhow::Result<PathList> {
    let file = file.context("Deox can't find a folder to keep this list in.")?;
    let mut list = PathList::load(file)?;
    change(&mut list)?;
    list.save(file)?;
    Ok(list)
}

/// A window with a message and a button that closes it; returns whether it was closed.
fn message_dialog(ctx: &egui::Context, title: &str, message: &str, escape: bool) -> bool {
    let mut close = false;
    egui::Window::new(title).collapsible(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
        ui.set_width(dialog_width(ctx, 480.0));
        ui.label(message);
        ui.add_space(6.0);
        close = ui.button("Close").clicked();
    });
    close || escape
}

impl eframe::App for DeoxApp {
    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(msg) = self.rx.try_recv() {
            self.handle(msg);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let modal = self.modal_open();
        ui.add_enabled_ui(!modal, |ui| {
            egui::Panel::top("top").show(ui, |ui| self.top_bar(ui));
            let frame = egui::Frame::central_panel(ui.style()).inner_margin(egui::Margin::symmetric(20, 14));
            egui::CentralPanel::default().frame(frame).show(ui, |ui| self.central(ui));
        });
        self.dialogs(&ctx);
    }
}

fn describe(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Deleted | Outcome::WouldDelete => "ok".into(),
        Outcome::Protected => "Protected location".into(),
        Outcome::NotDeletable => "Can't be removed".into(),
        Outcome::Missing => "Already gone".into(),
        Outcome::Changed => "Changed since the scan".into(),
        Outcome::KeptCopy => "The copy to keep is gone, changed or also selected".into(),
        Outcome::Failed(_) => "Windows refused to move them (hover for the technical detail)".into(),
        // A move never ends this way.
        Outcome::Emptied => "ok".into(),
    }
}

/// Count and size of the findings Deox can actually move; installed programs are only reported.
fn removable(report: &Report) -> (usize, u64) {
    report.findings.iter().filter(|f| f.confidence != Confidence::Info).fold((0, 0), |(n, s), f| (n + 1, s + f.size))
}

/// The colour key and how much was scanned, across the full width so the key never wraps.
fn scan_notes(ui: &mut egui::Ui, results: &Results) {
    legend_line(ui);
    let skipped = if results.unreadable > 0 { format!(" {} couldn't be read.", paths(results.unreadable)) } else { String::new() };
    // Windows keeps many of its files under several names, and each name is counted.
    let links = if results.tree().is_some_and(|tree| covers_windows(&tree.path(FolderTree::ROOT))) {
        " Hard links count under each name, so totals can exceed the space used."
    } else {
        ""
    };
    // Only a quick scan comes without the files it read.
    let quick = if results.scanned.is_none() { " A quick scan, without duplicates." } else { "" };
    ui.label(RichText::new(format!("{} files scanned.{skipped}{links}{quick}", results.files)).weak());
}

/// Whether the Windows folder is `root` or lies below it.
fn covers_windows(root: &std::path::Path) -> bool {
    let root = root.as_os_str().to_ascii_lowercase();
    std::env::var_os("SystemRoot")
        .is_some_and(|windows| std::path::Path::new(&windows.to_ascii_lowercase()).starts_with(root))
}

/// The spare copies at `shown`, set out under the copy each of them duplicates; the groups that
/// would free the most come first.
fn duplicate_rows(findings: &[Finding], shown: Vec<usize>) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut groups: HashMap<&std::path::Path, Vec<usize>> = HashMap::new();
    for i in shown {
        match &findings[i].kept {
            Some(kept) => groups.entry(&kept.path).or_default().push(i),
            None => rows.push(Row::Item(i)),
        }
    }
    let mut groups: Vec<_> = groups.into_iter().collect();
    groups.sort_by_cached_key(|(kept, copies)| (Reverse(copies.iter().map(|i| findings[*i].size).sum::<u64>()), *kept));
    for (_, mut copies) in groups {
        copies.sort_by_key(|i| &findings[*i].path);
        rows.push(Row::Kept { first: copies[0], copies: copies.len() });
        rows.extend(copies.into_iter().map(Row::Item));
    }
    rows
}

/// The last part of a path, and the folder it is in.
fn name_and_folder(path: &std::path::Path) -> (String, String) {
    let name = path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned());
    (name, path.parent().map(|folder| folder.display().to_string()).unwrap_or_default())
}

/// Indices of findings that pass the current filter and can be selected for removal (optionally within one category).
fn selectable<'a>(report: &'a Report, visible: &'a [bool], category: Option<Category>) -> impl Iterator<Item = usize> + 'a {
    report.findings.iter().enumerate().filter_map(move |(i, f)| {
        let in_group = category.is_none_or(|c| f.category == c);
        (in_group && f.confidence != Confidence::Info && visible.get(i).copied().unwrap_or(false)).then_some(i)
    })
}

/// Case-insensitive match on a finding's path or rule name; an empty filter matches everything.
fn matches_filter(finding: &Finding, needle: &str) -> bool {
    needle.is_empty()
        || finding.path.to_string_lossy().to_lowercase().contains(needle)
        || finding.rule.to_lowercase().contains(needle)
}

#[cfg(test)]
mod screens_test;

#[cfg(test)]
mod readme_pictures;
