//! Drives the screens the way a person would. Set `DEOX_SCREENS` to also render each one to a PNG
//! under `target/screens`, which needs a GPU adapter; without it the tests run headless.

use super::*;
use deox_core::delete::DeleteEntry;
use deox_core::report::KeptCopy;
use deox_core::scan::IndexBuilder;
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::{wgpu::WgpuTestRenderer, Harness};
use std::fs;
use std::path::Path;

fn finding(path: &Path, size: u64, category: Category, confidence: Confidence) -> Finding {
    Finding {
        path: path.to_path_buf(),
        size,
        modified: None,
        category,
        confidence,
        rule: "demo".into(),
        reason: "Demo finding".into(),
        uninstall: None,
        kept: None,
    }
}

/// Findings and a made-up scan, so no files are written.
struct Demo {
    findings: Vec<Finding>,
    scanned: Scanned,
    files: u64,
}

fn demo_at(root: &Path) -> Demo {
    let mut builder = IndexBuilder::new(root);
    for i in 0..40u64 {
        for (name, base, step) in
            [("Temp/t", 20_000, 3_000), ("Cache/Chrome/c", 60_000, 9_000), ("Projects/app/node_modules/m", 15_000, 2_000), ("Downloads/d", 90_000, 20_000)]
        {
            builder.file(&root.join(format!("{name}{i}.bin")), base + i * step, None);
        }
    }
    let index = builder.finish();
    let findings = vec![
        finding(&root.join("Temp"), 2_000_000, Category::Temp, Confidence::Safe),
        finding(&root.join("Cache/Chrome"), 4_000_000, Category::AppCache, Confidence::Safe),
        finding(&root.join("Projects/app/node_modules"), 1_500_000, Category::DevArtifact, Confidence::Review),
        finding(&root.join("Downloads/d39.bin"), 870_000, Category::Duplicate, Confidence::Review),
    ];
    let tree = FolderTree::build(&index, &findings);
    Demo { files: index.files.len() as u64, findings, scanned: Scanned { index, tree } }
}

fn demo() -> Demo {
    demo_at(Path::new(r"C:\Demo"))
}

/// Pictures need a GPU, so they are only made when `DEOX_SCREENS` is set.
fn pictures() -> bool {
    std::env::var_os("DEOX_SCREENS").is_some()
}

static GPU: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Rendering on the GPU from several threads at once crashes, so each test takes turns.
fn gpu() -> std::sync::MutexGuard<'static, ()> {
    GPU.lock().unwrap_or_else(|e| e.into_inner())
}

fn harness(size: egui::Vec2, make: impl FnOnce(&mut DeoxApp) + 'static) -> Harness<'static, DeoxApp> {
    let mut builder = Harness::builder().with_size(size).with_step_dt(0.05).with_max_steps(40).with_context_setup(configure_theme);
    if pictures() {
        builder = builder.renderer(WgpuTestRenderer::new());
    }
    builder.build_eframe(|cc| {
        let mut app = DeoxApp::new(cc.egui_ctx.clone());
        make(&mut app);
        app
    })
}

fn results_harness(size: egui::Vec2) -> Harness<'static, DeoxApp> {
    let Demo { findings, scanned, files } = demo();
    harness(size, move |app| app.set_results(findings, files, 0, Some(scanned)))
}

/// The results with the Cleanup tab open; they start in the explorer.
fn cleanup_harness(size: egui::Vec2) -> Harness<'static, DeoxApp> {
    let mut harness = results_harness(size);
    harness.state_mut().tab = Tab::Cleanup;
    harness
}

fn shot(harness: &mut Harness<'_, DeoxApp>, name: &str) {
    harness.run();
    if !pictures() {
        return;
    }
    let image = harness.render().expect("render");
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/screens");
    fs::create_dir_all(&dir).unwrap();
    image.save(dir.join(format!("{name}.png"))).unwrap();
}

const WIDE: egui::Vec2 = egui::vec2(1100.0, 720.0);
const NARROW: egui::Vec2 = egui::vec2(720.0, 720.0);

#[test]
fn start_screen() {
    let _gpu = gpu();
    let mut h = harness(WIDE, |_| {});
    shot(&mut h, "home");
    assert!(h.query_by_label("Scan").is_some());
    assert!(h.query_by_label("Move to Recycle Bin…").is_none());
}

#[test]
fn scan_screen() {
    let _gpu = gpu();
    let mut h = harness(WIDE, |app| {
        app.phase = Phase::Scanning;
        app.scan_root = r"C:\Users\you".into();
        app.status = "Step 2 of 4: applying cleanup rules".into();
        app.files_seen = 123_456;
        app.bytes_seen = 48_000_000_000;
        app.scan_folder = r"C:\Users\you\AppData\Local\Temp".into();
    });
    shot(&mut h, "scan");
    assert!(h.query_by_label_contains("Step 2 of 4").is_some());
    assert!(h.query_by_label("Cancel").is_some());
    assert!(h.query_by_label_contains("123456 files").is_some());
}

#[test]
fn results_screen() {
    let _gpu = gpu();
    let mut h = cleanup_harness(WIDE);
    shot(&mut h, "results");
    assert!(h.query_by_label("Move to Recycle Bin…").is_some());
}

#[test]
fn results_open_in_the_explorer_and_the_tabs_switch_at_any_width() {
    let _gpu = gpu();
    for (size, name) in [(NARROW, "narrow"), (WIDE, "wide")] {
        let mut h = results_harness(size);
        shot(&mut h, &format!("explorer_{name}"));
        assert!(h.query_by_label("in this folder").is_some(), "the explorer comes first");
        assert!(h.query_by_label("Filter:").is_none());
        assert!(h.query_by_label("Move to Recycle Bin…").is_none());

        h.get_by_label_contains("Cleanup (4 · ").click();
        shot(&mut h, &format!("cleanup_{name}"));
        assert!(h.query_by_label("Filter:").is_some());
        assert!(h.query_by_label("Move to Recycle Bin…").is_some());
        assert!(h.query_by_label("in this folder").is_none(), "the list has the whole window");

        h.get_by_label("Disk Explorer").click();
        h.run();
        assert!(h.query_by_label("in this folder").is_some());
    }
}

#[test]
fn selecting_in_the_explorer_updates_the_cleanup_tab_title() {
    let _gpu = gpu();
    let mut h = results_harness(WIDE);
    h.state_mut().selected.clear();
    h.run();
    assert!(h.query_by_label_contains(" · 0 selected)").is_some());

    h.get_by_label("Select Safe here").click();
    h.run();

    assert!(h.query_by_label_contains(" · 2 selected)").is_some());
    assert!(h.state().tab == Tab::Explorer);
}

#[test]
fn duplicates_start_collapsed_and_come_last() {
    let _gpu = gpu();
    let mut h = results_harness(WIDE);
    h.run();
    assert!(h.state().collapsed.contains(&Category::Duplicate));
    assert!(!h.state().collapsed.contains(&Category::Temp));
    let last = h.state().rows.iter().rev().find_map(|r| match r {
        Row::Header { category, .. } => Some(*category),
        Row::Kept { .. } | Row::Item(_) => None,
    });
    assert_eq!(last, Some(Category::Duplicate));
}

/// The demo with its duplicates listed and opened: two spare copies of `d0`, a larger one of `d3`,
/// and one whose kept copy sits in the temporary folder that starts selected.
fn duplicates_harness(size: egui::Vec2) -> Harness<'static, DeoxApp> {
    let root = Path::new(r"C:\Demo");
    let Demo { mut findings, scanned, files } = demo();
    findings.retain(|f| f.category != Category::Duplicate);
    for (spare, size, kept) in [
        (r"Downloads\d1.bin", 300_000, r"Downloads\d0.bin"),
        (r"Downloads\d2.bin", 300_000, r"Downloads\d0.bin"),
        (r"Downloads\d4.bin", 870_000, r"Downloads\d3.bin"),
        (r"Downloads\d5.bin", 100_000, r"Temp\t0.bin"),
    ] {
        let kept = Some(KeptCopy { path: root.join(kept), modified: None, protected: false });
        findings.push(Finding { kept, ..finding(&root.join(spare), size, Category::Duplicate, Confidence::Review) });
    }
    harness(size, move |app| {
        app.set_results(findings, files, 0, Some(scanned));
        app.tab = Tab::Cleanup;
        app.collapsed = [Category::Temp, Category::AppCache, Category::DevArtifact].into();
        app.rebuild_rows();
    })
}

/// The duplicate rows as the names of their files, the kept ones marked.
fn duplicate_lines(app: &DeoxApp) -> Vec<String> {
    let findings = &app.results.as_ref().unwrap().report.findings;
    let name = |path: &Path| path.file_name().unwrap().to_string_lossy().into_owned();
    app.rows
        .iter()
        .filter_map(|row| match row {
            Row::Kept { first, copies } => Some(format!("{} kept, {copies}", name(&findings[*first].kept.as_ref()?.path))),
            Row::Item(i) => Some(name(&findings[*i].path)),
            Row::Header { .. } => None,
        })
        .collect()
}

#[test]
fn duplicates_are_listed_under_the_copy_that_stays() {
    let _gpu = gpu();
    let mut h = duplicates_harness(NARROW);
    shot(&mut h, "duplicates");

    let expected = ["d3.bin kept, 1", "d4.bin", "d0.bin kept, 2", "d1.bin", "d2.bin", "t0.bin kept, 1", "d5.bin"];
    assert_eq!(duplicate_lines(h.state()), expected);
    assert_eq!(h.query_all_by_label("Kept").count(), 3);
    assert!(h.query_by_label("2 spare copies").is_some());
    assert!(h.query_by_label_contains("d1.bin (").is_some(), "a spare copy has a checkbox");
    assert!(h.query_by_label_contains("d0.bin (").is_none(), "the kept one has none");
    // The temporary folder is selected, and the kept copy of d5 lies in it.
    assert_eq!(h.query_all_by_label("Also selected, so its copies will be skipped").count(), 1);

    h.get_by_label("Select all in Duplicate files").click();
    h.run();
    let state = h.state();
    let findings = &state.results.as_ref().unwrap().report.findings;
    assert_eq!(state.selected.iter().filter(|i| findings[**i].category == Category::Duplicate).count(), 4);

    h.state_mut().filter = "d1.bin".into();
    h.state_mut().rebuild_rows();
    assert_eq!(duplicate_lines(h.state()), ["d0.bin kept, 1", "d1.bin"]);
}

#[test]
fn a_kept_copy_leads_to_its_place_and_takes_its_group_when_it_is_moved() {
    let _gpu = gpu();
    let mut h = duplicates_harness(WIDE);
    h.run();

    // The folder that holds the kept copy of d5 is moved: nothing is known to duplicate it any more.
    let temp = HashSet::from([PathBuf::from(r"C:\Demo\Temp")]);
    h.state_mut().drop_findings(&temp);
    h.run();
    assert_eq!(duplicate_lines(h.state()), ["d3.bin kept, 1", "d4.bin", "d0.bin kept, 2", "d1.bin", "d2.bin"]);

    h.get_by_label("d0.bin").click();
    h.step();
    h.get_by_label("d0.bin").click();
    h.run();

    assert!(h.state().tab == Tab::Explorer);
    assert_eq!(h.state().map.folder, folder_id(h.state(), r"C:\Demo\Downloads"));
}

#[test]
fn a_spare_copy_can_be_kept_instead_and_the_selection_changes_places() {
    let _gpu = gpu();
    let mut h = duplicates_harness(WIDE);
    let state = h.state_mut();
    let findings = &state.results.as_ref().unwrap().report.findings;
    let d1 = findings.iter().position(|f| f.path.ends_with("d1.bin")).unwrap();
    state.selected.insert(d1);
    h.run();

    h.get_by_label("d1.bin").click_secondary();
    h.run();
    h.get_by_label("Keep this copy instead").click();
    h.run();

    let expected = ["d3.bin kept, 1", "d4.bin", "d1.bin kept, 2", "d0.bin", "d2.bin", "t0.bin kept, 1", "d5.bin"];
    assert_eq!(duplicate_lines(h.state()), expected);
    let state = h.state();
    let findings = &state.results.as_ref().unwrap().report.findings;
    let selected = |name: &str| state.selected.iter().any(|i| findings[*i].path.ends_with(name));
    assert!(selected("d0.bin") && !selected("d2.bin"), "d0 took the place of the selected d1");

    // An ignored copy that stops being the kept one is still left alone.
    h.state_mut().ignored.add(Path::new(r"C:\Demo\Downloads\d3.bin")).unwrap();
    h.get_by_label("d4.bin").click_secondary();
    h.run();
    h.get_by_label("Keep this copy instead").click();
    h.run();
    assert_eq!(duplicate_lines(h.state()), expected[2..]);
}

#[test]
fn one_menu_choice_changes_the_kept_copy_of_every_group() {
    let _gpu = gpu();
    let mut h = duplicates_harness(NARROW);
    let results = h.state_mut().results.as_mut().unwrap();
    for finding in results.report.findings.iter_mut().filter(|f| f.path.ends_with("d2.bin")) {
        finding.modified = Some(std::time::SystemTime::UNIX_EPOCH);
    }
    h.run();

    h.get_by_label("Keep…").click();
    h.run();
    shot(&mut h, "duplicates_keep_menu");
    h.get_by_label("The newest copy").click();
    h.run();

    // Only d2 has a time at all, so it is the newest of its group and the others stay as they were.
    let expected = ["d3.bin kept, 1", "d4.bin", "d2.bin kept, 2", "d0.bin", "d1.bin", "t0.bin kept, 1", "d5.bin"];
    assert_eq!(duplicate_lines(h.state()), expected);
}

#[test]
fn a_reference_folder_takes_over_its_groups_until_it_is_removed_from_the_list() {
    let _gpu = gpu();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("references.txt");
    let mut h = duplicates_harness(SMALLEST);
    h.state_mut().use_reference_file(Some(file.clone()));
    h.run();

    h.get_by_label("d5.bin").click_secondary();
    h.run();
    h.get_by_label("Use its folder as reference").click();
    h.run();

    assert_eq!(fs::read_to_string(&file).unwrap().trim(), r"C:\Demo\Downloads");
    // Nothing in Downloads is offered any more; the copy of d5 outside it is.
    assert_eq!(duplicate_lines(h.state()), ["d5.bin kept, 1", "t0.bin"]);

    // The row of buttons holds up with a filter and both lists in use.
    h.state_mut().ignored.add(Path::new(r"C:\Elsewhere")).unwrap();
    h.state_mut().filter = "bin".into();
    h.state_mut().rebuild_rows();
    shot(&mut h, "duplicates_reference");
    let (matches, ignored) = (h.get_by_label("1 match").rect(), h.get_by_label("Ignored paths (1)").rect());
    assert!(matches.max.x < ignored.min.x, "{matches:?} {ignored:?}");

    h.get_by_label("Reference folders (1)").click();
    shot(&mut h, "reference_dialog");
    h.get_by_label("Remove").click();
    h.run();
    assert_eq!(fs::read_to_string(&file).unwrap(), "");
    assert!(h.query_by_label("No reference folder yet.").is_some());
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(!h.state().show_references);
}

#[test]
fn a_long_kept_name_leaves_room_for_the_warning_beside_it() {
    let _gpu = gpu();
    let temp = Path::new(r"C:\Demo\Temp");
    let name = "quarterly-financial-report-final-version-reviewed-and-approved-copy.bin";
    let kept = Some(KeptCopy { path: temp.join(name), modified: None, protected: false });
    let findings = vec![
        finding(temp, 2_000_000, Category::Temp, Confidence::Safe),
        Finding { kept, ..finding(Path::new(r"C:\Demo\spare.bin"), 100_000, Category::Duplicate, Confidence::Review) },
    ];
    let Demo { scanned, files, .. } = demo();
    let mut h = harness(SMALLEST, move |app| {
        app.set_results(findings, files, 0, Some(scanned));
        app.tab = Tab::Cleanup;
        app.collapsed = [Category::Temp].into();
        app.rebuild_rows();
    });
    shot(&mut h, "duplicates_long_name");

    let warning = h.get_by_label("Also selected, so its copies will be skipped").rect();
    assert!(warning.max.x <= SMALLEST.x, "the warning stays in the window: {warning:?}");
    assert!(h.get_by_label(name).rect().width() > 100.0, "and part of the name is still shown");

    h.get_by_label(name).hover();
    for _ in 0..30 {
        h.step();
    }
    assert!(h.query_by_label_contains("It is also selected").is_some(), "the row's description says it too");
}

#[test]
fn only_safe_items_start_selected() {
    let _gpu = gpu();
    let mut h = results_harness(WIDE);
    h.run();
    let state = h.state();
    let report = &state.results.as_ref().unwrap().report;
    assert_eq!(state.selected.len(), 2);
    assert!(state.selected.iter().all(|i| report.findings[*i].confidence == Confidence::Safe));
}

#[test]
fn nothing_selected_disables_the_move_button() {
    let _gpu = gpu();
    let mut h = cleanup_harness(WIDE);
    h.run();
    assert!(!h.get_by_label("Move to Recycle Bin…").accesskit_node().is_disabled());

    h.get_by_label("Clear").click();
    h.run();

    assert!(h.state().selected.is_empty());
    assert!(h.get_by_label("Move to Recycle Bin…").accesskit_node().is_disabled());
}

#[test]
fn select_all_safe_restores_the_selection() {
    let _gpu = gpu();
    let mut h = cleanup_harness(WIDE);
    h.run();
    h.get_by_label("Clear").click();
    h.run();

    h.get_by_label("Select all Safe").click();
    h.run();

    assert_eq!(h.state().selected.len(), 2);
}

#[test]
fn double_clicking_a_row_shows_it_on_the_map() {
    let _gpu = gpu();
    let mut h = cleanup_harness(WIDE);
    h.run();
    assert_eq!(h.state().map.folder, FolderTree::ROOT);

    h.get_by_label("Chrome").click();
    h.step();
    h.get_by_label("Chrome").click();
    h.run();

    assert!(h.state().tab == Tab::Explorer);
    assert_ne!(h.state().map.folder, FolderTree::ROOT, "the map opens the folder that holds the item");
    assert!(h.state().map.picked.is_some(), "and points out the item");
    shot(&mut h, "results_after_double_click");
}

#[test]
fn the_map_survives_a_move_to_the_recycle_bin() {
    let _gpu = gpu();
    let mut h = results_harness(WIDE);
    h.run();
    let gone: HashSet<PathBuf> = h.state().results.as_ref().unwrap().report.findings.iter().take(1).map(|f| f.path.clone()).collect();
    let before = h.state().results.as_ref().unwrap().tree().unwrap().node(FolderTree::ROOT).size;

    h.state_mut().drop_findings(&gone);
    shot(&mut h, "results_after_move");

    let results = h.state().results.as_ref().unwrap();
    let tree = results.tree().expect("the tree is kept");
    assert!(tree.node(FolderTree::ROOT).size < before, "its sizes shrink instead of the map disappearing");
    assert_eq!(results.report.findings.len(), 3);
}

#[test]
fn moving_a_folder_drops_what_was_inside_it_while_the_map_shows_it() {
    let _gpu = gpu();
    let Demo { mut findings, scanned, files } = demo();
    let temp = Path::new(r"C:\Demo\Temp");
    findings.push(finding(&temp.join("t0.bin"), 20_000, Category::Duplicate, Confidence::Review));
    let (temp_id, _) = scanned.tree.locate(temp);
    let mut h = harness(NARROW, move |app| app.set_results(findings, files, 0, Some(scanned)));
    h.run();
    h.state_mut().map.open(temp_id, 0.0, None);
    h.run();

    h.state_mut().drop_findings(&HashSet::from([temp.to_path_buf()]));
    h.run();

    let results = h.state().results.as_ref().unwrap();
    assert!(results.report.findings.iter().all(|f| !f.path.starts_with(temp)));
    assert_eq!(results.scanned.as_ref().unwrap().index.files.len(), files as usize - 40);
    assert!(h.query_by_label("This folder is empty.").is_some());
}

#[test]
fn a_long_folder_name_does_not_push_the_size_out_of_the_window() {
    let _gpu = gpu();
    let deep = r"AppData\Local\Google\Chrome\User Data\Default\Service Worker\CacheStorage\Deeply Nested Folder Name";
    let root = format!(r"C:\Users\Some Person\{deep}\{deep}");
    let Demo { findings, scanned, files } = demo_at(Path::new(&root));
    let mut h = harness(WIDE, move |app| app.set_results(findings, files, 0, Some(scanned)));
    shot(&mut h, "results_long_name");

    let sizes: Vec<egui::Rect> = h.query_all_by_label_contains("MB").map(|n| n.rect()).filter(|r| r.min.y > 560.0).collect();
    assert!(!sizes.is_empty(), "the size under the map is shown");
    assert!(sizes.iter().all(|r| r.max.x <= WIDE.x), "and stays inside the window: {sizes:?}");
}

#[test]
fn long_root_breadcrumb_stays_on_one_line() {
    let _gpu = gpu();
    let mut short = results_harness(WIDE);
    short.run();
    let baseline_y = short.get_by_label("in this folder").rect().min.y;

    let deep = r"AppData\Local\Google\Chrome\User Data\Default\Service Worker\CacheStorage\Deeply Nested Folder Name";
    let root = format!(r"C:\Users\Some Person\{deep}\{deep}");
    let Demo { findings, scanned, files } = demo_at(Path::new(&root));
    let mut long = harness(WIDE, move |app| app.set_results(findings, files, 0, Some(scanned)));
    long.run();
    assert!(
        (long.get_by_label("in this folder").rect().min.y - baseline_y).abs() < 1.0,
        "a long root path should truncate instead of wrapping the breadcrumb"
    );

    long.state_mut().tab = Tab::Cleanup;
    long.run();
    long.get_by_label("Chrome").click();
    long.step();
    long.get_by_label("Chrome").click();
    long.run();
    assert!(
        (long.get_by_label("in this folder").rect().min.y - baseline_y).abs() < 1.0,
        "drilling into a subfolder keeps the breadcrumb on one line"
    );
}

#[test]
fn deep_breadcrumb_stays_inside_the_window() {
    let _gpu = gpu();
    let root = Path::new(r"C:\Demo");
    let deep_rel = Path::new("level1/level2/level3/level4/level5/level6/level7/level8/level9");
    let deep_dir = root.join(deep_rel);
    let mut builder = IndexBuilder::new(root);
    builder.file(&deep_dir.join("deep.bin"), 4_000_000, None);
    let index = builder.finish();
    let findings = vec![finding(&deep_dir, 4_000_000, Category::AppCache, Confidence::Safe)];
    let tree = FolderTree::build(&index, &findings);
    let (deep_id, _) = tree.locate(&deep_dir);
    let mut h = harness(WIDE, move |app| app.set_results(findings, 1, 0, Some(Scanned { index, tree })));
    h.run();

    h.state_mut().map.open(deep_id, 0.0, None);
    h.run();

    let last_crumb = h
        .query_all_by_label("level9")
        .min_by_key(|n| n.rect().min.y as i32)
        .expect("level9 breadcrumb")
        .rect();
    assert!(last_crumb.max.x <= WIDE.x, "last breadcrumb {last_crumb:?} stays inside the window");
}

#[test]
fn ctrl_a_selects_only_visible_removable_items() {
    let _gpu = gpu();
    let Demo { mut findings, scanned, files } = demo();
    findings.push(Finding {
        path: PathBuf::new(),
        size: 1_000_000,
        modified: None,
        category: Category::Bloatware,
        confidence: Confidence::Info,
        rule: "Cache Cleaner App".into(),
        reason: "Installed program".into(),
        uninstall: Some("ms-settings:appsfeatures".into()),
        kept: None,
    });
    let mut h = harness(WIDE, move |app| {
        app.set_results(findings, files, 0, Some(scanned));
        app.tab = Tab::Cleanup;
    });
    h.run();
    h.get_by_label("Clear").click();
    h.run();
    assert!(h.state().selected.is_empty());

    // Matches both Cache/Chrome (Safe) and "Cache Cleaner App" (Info), while hiding Temp, node_modules, d39.bin.
    h.state_mut().filter = "Cache".into();
    h.state_mut().rebuild_rows();
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run();

    let state = h.state();
    let report = &state.results.as_ref().unwrap().report;
    assert_eq!(state.selected.len(), 1);
    let chosen = &report.findings[*state.selected.iter().next().unwrap()];
    assert!(chosen.path.ends_with("Chrome"));
    assert_ne!(chosen.confidence, Confidence::Info);

    // Group checkbox toggles visible items in that category.
    h.get_by_label("Select all in Application caches").click();
    h.run();
    assert!(h.state().selected.is_empty(), "toggling Application caches off clears Chrome");
    h.get_by_label("Select all in Application caches").click();
    h.run();
    assert_eq!(h.state().selected.len(), 1);
}

#[test]
fn results_without_a_map_still_show_the_list() {
    let _gpu = gpu();
    let Demo { findings, files, .. } = demo();
    let mut h = harness(WIDE, move |app| app.set_results(findings, files, 0, None));
    shot(&mut h, "results_no_map");
    assert!(h.query_by_label("Filter:").is_some());
    assert!(h.get_by_label("Disk Explorer").accesskit_node().is_disabled());
}

/// Names of the rows of the directory tree, top to bottom.
fn tree_rows(app: &DeoxApp) -> Vec<String> {
    let scanned = app.results.as_ref().unwrap().scanned.as_ref().unwrap();
    let name = |entry| match entry {
        Entry::Folder(id) => scanned.tree.node(id).name.clone(),
        Entry::File(position) => scanned.index.files[position].name.to_string_lossy().into_owned(),
    };
    app.directory.lines.iter().map(|line| name(line.entry)).collect()
}

fn folder_id(app: &DeoxApp, path: &str) -> usize {
    let (id, exact) = app.results.as_ref().unwrap().tree().unwrap().locate(Path::new(path));
    assert!(exact, "{path} is a folder of the demo");
    id
}

#[test]
fn the_directory_tree_lists_folders_largest_first_and_every_file_of_an_opened_one() {
    let _gpu = gpu();
    let mut h = results_harness(WIDE);
    h.run();
    assert_eq!(tree_rows(h.state()), ["Demo", "Downloads", "Cache", "Temp", "Projects"]);
    assert!(h.query_by_label_contains("Temp, ").unwrap().accesskit_node().label().unwrap().ends_with("Safe"));

    h.get_by_label("Expand Downloads").click();
    h.run();
    let rows = tree_rows(h.state());
    assert_eq!(rows.len(), 45);
    assert_eq!(rows[1..4], ["Downloads", "d39.bin", "d38.bin"]);

    h.get_by_label("Collapse Downloads").click();
    h.run();
    assert_eq!(tree_rows(h.state()).len(), 5);
}

#[test]
fn selecting_in_the_tree_opens_the_same_place_in_the_map() {
    let _gpu = gpu();
    let mut h = results_harness(WIDE);
    h.run();
    h.get_by_label_contains("Cache, ").click();
    h.run();
    let cache = folder_id(h.state(), r"C:\Demo\Cache");
    assert_eq!(h.state().map.folder, cache);
    assert!(h.state().directory.selected == Entry::Folder(cache));

    h.get_by_label("Expand Downloads").click();
    h.run();
    h.get_by_label_contains("d38.bin, ").click();
    h.run();
    assert_eq!(h.state().map.folder, folder_id(h.state(), r"C:\Demo\Downloads"));
    assert!(matches!(h.state().map.picked, Some(Pick::File { index: 1, .. })), "its rectangle is pointed out");
    assert!(matches!(h.state().directory.selected, Entry::File(_)), "the map does not take the selection back");
}

#[test]
fn moving_in_the_map_reveals_the_place_in_the_tree_and_scrolls_to_it() {
    let _gpu = gpu();
    let mut h = results_harness(WIDE);
    h.run();
    let downloads = folder_id(h.state(), r"C:\Demo\Downloads");
    assert!(h.query_by_label_contains("d0.bin, ").is_none());

    // The smallest file of the folder, far below the first screen of the tree.
    h.state_mut().map.open(downloads, 0.0, None);
    h.state_mut().map.picked = Some(Pick::File { folder: downloads, index: 39 });
    h.run();

    assert!(matches!(h.state().directory.selected, Entry::File(_)));
    assert!(h.query_by_label_contains("d0.bin, ").is_some(), "the row is on screen");

    let chrome = folder_id(h.state(), r"C:\Demo\Cache\Chrome");
    h.state_mut().map.open(chrome, 0.0, None);
    h.run();
    assert!(h.state().directory.selected == Entry::Folder(chrome));
    assert!(tree_rows(h.state()).contains(&"Chrome".to_string()), "the folders above it are opened");
    shot(&mut h, "explorer_revealed");
}

#[test]
fn arrow_keys_walk_the_directory_tree() {
    let _gpu = gpu();
    let mut h = results_harness(WIDE);
    h.run();
    let press = |h: &mut Harness<'_, DeoxApp>, key| {
        h.key_press(key);
        h.run();
        let state = h.state();
        let scanned = state.results.as_ref().unwrap().scanned.as_ref().unwrap();
        match state.directory.selected {
            Entry::Folder(id) => scanned.tree.node(id).name.clone(),
            Entry::File(position) => scanned.index.files[position].name.to_string_lossy().into_owned(),
        }
    };

    assert_eq!(press(&mut h, egui::Key::ArrowDown), "Downloads");
    assert_eq!(h.state().map.folder, folder_id(h.state(), r"C:\Demo\Downloads"), "the map follows");
    assert_eq!(press(&mut h, egui::Key::ArrowRight), "Downloads");
    assert_eq!(press(&mut h, egui::Key::ArrowRight), "d39.bin");
    assert_eq!(press(&mut h, egui::Key::ArrowLeft), "Downloads");
    assert_eq!(press(&mut h, egui::Key::ArrowLeft), "Downloads");
    assert_eq!(tree_rows(h.state()).len(), 5, "the folder is closed again");
    assert_eq!(press(&mut h, egui::Key::End), "Projects");
    assert_eq!(press(&mut h, egui::Key::Home), "Demo");

    h.get_by_label_contains("Cache, ").click();
    h.run();
    assert_eq!(press(&mut h, egui::Key::ArrowDown), "Temp", "the keys carry on from a clicked row");
}

#[test]
fn what_was_moved_leaves_the_directory_tree() {
    let _gpu = gpu();
    let mut h = results_harness(WIDE);
    h.run();
    h.get_by_label_contains("Temp, ").click();
    h.run();
    h.state_mut().drop_findings(&HashSet::from([PathBuf::from(r"C:\Demo\Temp")]));
    h.run();

    assert_eq!(tree_rows(h.state()), ["Demo", "Downloads", "Cache", "Projects"]);

    // The map still shows the folder that is gone; the keys keep working.
    h.key_press(egui::Key::ArrowDown);
    h.run();
    assert_eq!(h.state().map.folder, folder_id(h.state(), r"C:\Demo\Downloads"));
}

#[test]
fn the_explorer_fits_the_smallest_window() {
    let _gpu = gpu();
    let size = egui::vec2(780.0, 520.0);
    let mut h = results_harness(size);
    shot(&mut h, "explorer_smallest");
    assert!(h.get_by_label("Select Safe here").rect().max.y <= size.y, "the map's buttons stay on screen");
    assert!(h.query_by_label_contains("Cache, ").is_some(), "and some of the tree is shown");
    assert!(h.query_by_label_contains("bin: ").is_some(), "next to the extension list");
}

/// A scan holding several file types: mkv takes the most, then zip, txt, log and no extension.
fn types_harness(size: egui::Vec2) -> Harness<'static, DeoxApp> {
    let mut builder = IndexBuilder::new(r"C:\Demo");
    for (name, bytes) in [
        ("Media/a.mkv", 9_000_000),
        ("Media/b.mkv", 3_000_000),
        ("Backup/c.zip", 6_000_000),
        ("Docs/d.txt", 2_000_000),
        ("Docs/e.log", 1_000_000),
        ("Docs/README", 500_000),
    ] {
        builder.file(&Path::new(r"C:\Demo").join(name), bytes, None);
    }
    let index = builder.finish();
    let tree = FolderTree::build(&index, &[]);
    harness(size, move |app| app.set_results(Vec::new(), 6, 0, Some(Scanned { index, tree })))
}

#[test]
fn the_extension_list_is_ordered_by_the_space_each_type_takes() {
    let _gpu = gpu();
    let mut h = types_harness(WIDE);
    shot(&mut h, "explorer_types");
    let top = |label: &str| h.get_by_label(label).rect().min.y;
    let rows = [
        top("mkv: 11.4 MB, 2 files"),
        top("zip: 5.7 MB, 1 file"),
        top("txt: 1.9 MB, 1 file"),
        top("log: 976.6 KB, 1 file"),
        top("(no ext): 488.3 KB, 1 file"),
    ];
    assert!(rows.windows(2).all(|pair| pair[0] < pair[1]), "{rows:?}");
}

#[test]
fn clicking_an_extension_points_it_out_in_the_map_until_clicked_again() {
    let _gpu = gpu();
    let mut h = types_harness(WIDE);
    h.run();
    assert!(h.state().map.coloring == Coloring::FileTypes, "the map starts with a color per type");
    h.get_by_label("Cleanup status").click();
    h.run();
    assert!(h.state().map.coloring == Coloring::CleanupStatus);

    h.get_by_label("zip: 5.7 MB, 1 file").click();
    shot(&mut h, "explorer_zip_pointed_out");
    assert_eq!(h.state().file_types.highlighted.as_deref(), Some("zip"));
    assert!(h.state().map.coloring == Coloring::FileTypes, "so that it can be seen");

    h.get_by_label("zip: 5.7 MB, 1 file").click();
    h.run();
    assert_eq!(h.state().file_types.highlighted, None);
}

#[test]
fn a_color_stays_with_its_extension_after_a_move() {
    let _gpu = gpu();
    let mut h = types_harness(WIDE);
    h.run();
    let colors = |app: &DeoxApp| ["mkv", "zip", "txt", "log"].map(|e| app.file_types.color(e, true));
    let before = colors(h.state());
    assert!(before[0] != before[1] && before[1] != before[2] && before[0] != before[2]);
    assert!(before[..3].iter().all(Option::is_some));
    assert_eq!(before[3], None, "the rest share the neutral color");
    h.get_by_label("mkv: 11.4 MB, 2 files").click();
    h.run();

    h.state_mut().drop_findings(&HashSet::from([PathBuf::from(r"C:\Demo\Media")]));
    h.run();

    assert_eq!(colors(h.state()), before, "zip does not take the color of the extension that left");
    assert_eq!(h.state().file_types.highlighted, None, "there is nothing left to point out");
    assert!(h.query_by_label_contains("mkv: ").is_none());
}

/// What the last frame asked to put on the clipboard.
fn copied(h: &Harness<'_, DeoxApp>) -> Option<String> {
    h.output().platform_output.commands.iter().find_map(|command| match command {
        egui::OutputCommand::CopyText(text) => Some(text.clone()),
        _ => None,
    })
}

/// Clicks the topmost button of that name: a context menu opens above the bar under the map.
fn click_topmost(h: &mut Harness<'_, DeoxApp>, label: &str) {
    h.query_all_by_label(label).min_by_key(|n| n.rect().min.y as i32).expect(label).click();
    h.step();
}

#[test]
fn a_right_click_in_the_tree_selects_the_entry_and_copies_its_path() {
    let _gpu = gpu();
    let mut h = results_harness(WIDE);
    h.run();
    h.get_by_label_contains("Cache, ").click_secondary();
    shot(&mut h, "tree_menu");
    assert_eq!(h.state().map.folder, folder_id(h.state(), r"C:\Demo\Cache"), "the map shows it too");
    assert_eq!(h.query_all_by_label("Open in Explorer").count(), 2, "in the menu and under the map");

    click_topmost(&mut h, "Copy path");

    assert_eq!(copied(&h).as_deref(), Some(r"C:\Demo\Cache"));
    h.run();
    assert_eq!(h.query_all_by_label("Copy path").count(), 1, "the menu closes");
}

#[test]
fn the_buttons_under_the_map_act_on_what_it_shows() {
    let _gpu = gpu();
    let mut h = results_harness(WIDE);
    h.run();

    click_topmost(&mut h, "Copy path");
    assert_eq!(copied(&h).as_deref(), Some(r"C:\Demo"));

    // The demo folders are made up, so Explorer is not started.
    h.get_by_label("Open in Explorer").click();
    h.run();
    assert!(h.state().error.as_deref().is_some_and(|e| e.starts_with(r#"Explorer could not show "C:\Demo""#)));
}

#[test]
fn a_right_click_on_a_suggestion_leads_to_its_place() {
    let _gpu = gpu();
    let mut h = cleanup_harness(WIDE);
    h.run();
    h.get_by_label("Chrome").click_secondary();
    shot(&mut h, "cleanup_menu");

    click_topmost(&mut h, "Copy path");
    assert_eq!(copied(&h).as_deref(), Some(r"C:\Demo\Cache/Chrome"));

    h.run();
    h.get_by_label("Chrome").click_secondary();
    h.run();
    h.get_by_label("Show in Disk Explorer").click();
    h.run();
    assert!(h.state().tab == Tab::Explorer);
    assert_eq!(h.state().directory.selected, Entry::Folder(folder_id(h.state(), r"C:\Demo\Cache\Chrome")));
}

#[test]
fn a_scan_is_paused_and_resumed_by_button_and_by_space() {
    let _gpu = gpu();
    let mut h = harness(WIDE, |app| {
        app.phase = Phase::Scanning;
        app.status = "Step 1 of 4: scanning files…".into();
        app.files_seen = 123_456;
    });
    h.run();

    h.key_press(egui::Key::Space);
    shot(&mut h, "scan_paused");
    assert!(h.state().cancel.is_paused());
    assert!(h.query_by_label_contains("Paused.").is_some());
    assert!(h.query_by_label_contains("123456 files").is_some(), "what was measured stays on screen");

    h.get_by_label("Resume").click();
    h.run();
    assert!(!h.state().cancel.is_paused());
    assert!(h.query_by_label_contains("Step 1 of 4").is_some());

    // Space still means one toggle with the button focused.
    h.get_by_label("Pause").focus();
    h.run();
    h.key_press(egui::Key::Space);
    h.run();
    assert!(h.state().cancel.is_paused());

    h.get_by_label("Cancel").click();
    h.run();
    assert!(h.state().cancel.is_cancelled());
    assert!(h.get_by_label("Resume").accesskit_node().is_disabled());
    assert!(h.query_by_label("Cancelling…").is_some());
}

#[test]
fn a_scan_that_covers_windows_says_that_totals_can_exceed_the_drive() {
    let _gpu = gpu();
    for (root, expected) in [(r"C:\", true), (r"C:\Demo", false)] {
        let Demo { findings, scanned, files } = demo_at(Path::new(root));
        let mut h = harness(WIDE, move |app| app.set_results(findings, files, 0, Some(scanned)));
        h.run();
        assert_eq!(h.query_by_label_contains("Hard links").is_some(), expected, "{root}");
    }
}

/// The Cleanup tab of the demo, keeping ignored paths in a folder of its own.
fn ignoring_harness() -> (Harness<'static, DeoxApp>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("ignored.txt");
    let mut h = cleanup_harness(WIDE);
    h.state_mut().use_ignore_file(Some(file));
    h.run();
    (h, dir)
}

fn saved(dir: &tempfile::TempDir) -> String {
    fs::read_to_string(dir.path().join("ignored.txt")).unwrap_or_default()
}

#[test]
fn an_ignored_path_leaves_the_suggestions_until_it_is_no_longer_ignored() {
    let _gpu = gpu();
    let (mut h, dir) = ignoring_harness();
    assert!(h.query_by_label_contains("Ignored paths").is_none());
    let before = h.state().selected.len();

    h.get_by_label("Chrome").click_secondary();
    h.run();
    h.get_by_label("Ignore this path").click();
    shot(&mut h, "cleanup_ignored");

    assert_eq!(saved(&dir).trim(), r"C:\Demo\Cache/Chrome");
    let state = h.state();
    let report = &state.results.as_ref().unwrap().report;
    assert_eq!(report.findings.len(), 3);
    assert!(report.findings.iter().all(|f| !f.path.ends_with("Chrome")));
    assert_eq!(state.selected.len(), before - 1, "the others stay selected as before");
    assert!(h.query_by_label_contains("Cleanup (3 · ").is_some());

    h.get_by_label("Ignored paths (1)").click();
    shot(&mut h, "ignored_dialog");
    h.get_by_label("Stop ignoring").click();
    h.run();
    assert_eq!(saved(&dir), "");
    assert!(h.query_by_label("No path is ignored.").is_some());
    h.get_by_label("Close").click();
    h.run();
    assert!(!h.state().show_ignored);
}

#[test]
fn ignoring_a_folder_in_the_explorer_covers_what_is_inside() {
    let _gpu = gpu();
    let (mut h, dir) = ignoring_harness();
    h.state_mut().tab = Tab::Explorer;
    h.run();
    h.get_by_label_contains("Cache, ").click();
    h.run();

    h.get_by_label("Ignore this path").click();
    h.run();

    assert_eq!(saved(&dir).trim(), r"C:\Demo\Cache");
    let state = h.state();
    assert_eq!(state.results.as_ref().unwrap().report.findings.len(), 3, "the Chrome cache lies inside");
    assert_eq!(state.directory.selected, Entry::Folder(folder_id(state, r"C:\Demo\Cache")), "the tree keeps its place");
    assert!(state.results.as_ref().unwrap().tree().unwrap().node(FolderTree::ROOT).safe < 3_000_000);
}

#[test]
fn a_list_that_cannot_be_read_is_reported_and_left_alone() {
    let _gpu = gpu();
    let (mut h, dir) = ignoring_harness();
    let damaged = [0xFF, 0xFE, 0xFD];
    fs::write(dir.path().join("ignored.txt"), damaged).unwrap();

    h.get_by_label("Chrome").click_secondary();
    h.run();
    h.get_by_label("Ignore this path").click();
    h.run();

    assert!(h.state().error.as_deref().is_some_and(|e| e.contains("cannot read the list of paths")));
    assert_eq!(h.state().results.as_ref().unwrap().report.findings.len(), 4);
    assert_eq!(fs::read(dir.path().join("ignored.txt")).unwrap(), damaged);
}

#[test]
fn skipped_rule_files_are_named_after_the_scan() {
    let _gpu = gpu();
    let Demo { findings, scanned, files } = demo();
    let mut h = harness(WIDE, move |app| {
        app.handle(Msg::Analysis(Box::new(worker::Analysis {
            findings,
            files,
            unreadable: 0,
            cancelled: false,
            scanned: Some(scanned),
            skipped_rules: vec![r"C:\rules\mine.toml: invalid rules file".into()],
        })));
    });
    shot(&mut h, "skipped_rules");

    assert!(h.query_by_label_contains(r"C:\rules\mine.toml").is_some());
    h.get_by_label("Close").click();
    h.run();
    assert_eq!(h.state().results.as_ref().unwrap().report.findings.len(), 4, "the results are there");
}

#[test]
fn a_rule_switched_off_in_its_window_takes_its_suggestions_along() {
    let _gpu = gpu();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("off.txt");
    let Demo { mut findings, scanned, files } = demo();
    // The first rule of the list, so that it is in view without scrolling.
    findings[0].rule = "User temporary files".into();
    let list = file.clone();
    let mut h = harness(NARROW, move |app| {
        app.set_results(findings, files, 0, Some(scanned));
        app.tab = Tab::Cleanup;
        app.switches_file = Some(list);
    });
    h.run();
    h.get_by_label("Rules").click();
    shot(&mut h, "rules_dialog");

    h.get_by_label("User temporary files").click();
    h.run();

    assert_eq!(fs::read_to_string(&file).unwrap(), "User temporary files\n");
    let report = &h.state().results.as_ref().unwrap().report;
    assert_eq!(report.findings.len(), 3);
    assert!(report.findings.iter().all(|f| f.rule != "User temporary files"));

    h.get_by_label("User temporary files").click();
    h.run();
    assert_eq!(fs::read_to_string(&file).unwrap(), "");
    assert_eq!(h.state().results.as_ref().unwrap().report.findings.len(), 3, "back after the next scan");

    h.get_by_label("Close").click();
    h.run();
    assert!(h.state().rules_dialog.is_none());
}

#[test]
fn the_quick_scan_is_offered_first_and_its_results_say_what_they_are() {
    let _gpu = gpu();
    let start = harness(NARROW, |_| {});
    assert!(start.query_by_label("Start a quick scan").is_some());
    assert_eq!(start.query_all_by_label("Quick scan").count(), 2, "the card's title, and beside Scan for later");

    let Demo { findings, files, .. } = demo();
    let mut h = harness(WIDE, move |app| app.set_results(findings, files, 0, None));
    shot(&mut h, "quick_results");
    assert!(h.state().tab == Tab::Cleanup);
    assert!(h.query_by_label_contains("A quick scan, without duplicates.").is_some());
}

const SMALLEST: egui::Vec2 = egui::vec2(780.0, 520.0);

/// The start screen of the smallest window, reading the action log from `log`.
fn history_harness(log: PathBuf) -> Harness<'static, DeoxApp> {
    let mut h = harness(SMALLEST, |app| app.log_file = Some(log));
    h.run();
    h.get_by_label("History").click();
    h.run();
    h
}

#[test]
fn history_lists_what_was_moved_and_what_was_skipped_in_the_smallest_window() {
    let _gpu = gpu();
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("actions.log");
    let mut text: String =
        (0..500).map(|i| format!("2026-11-19T22:31:45Z\tDELETED\t40960\tC:\\Users\\you\\AppData\\Local\\D3DSCache\\{i}.cache\n")).collect();
    text.push_str("2026-11-20T08:00:00Z\tSKIPPED:changed\t5\tC:\\Demo\\changed.tmp\n");
    text.push_str("2026-11-20T08:00:01Z\tFAILED:in use\t1500000000\tC:\\Demo\\a rather long folder name\\and a longer one inside it\\locked.bin\n");
    text.push_str("2026-11-20T08:00:02Z\tPENDING\t7\tC:\\Demo\\interrupted.tmp\n");
    text.push_str("half a li");
    fs::write(&log, text).unwrap();

    let mut h = history_harness(log);
    shot(&mut h, "history");

    for label in ["2026-11-20 08:00:00", "Moved", "Skipped: changed", "Failed", "No result", "503 items", "1 line of the log couldn't be read."] {
        assert!(h.query_all_by_label(label).next().is_some(), "{label}");
    }
    for button in ["Show log file", "Close"] {
        let rect = h.get_by_label(button).rect();
        assert!(rect.max.x <= SMALLEST.x && rect.max.y <= SMALLEST.y, "{button} is on screen: {rect:?}");
    }
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().history.is_none());
}

#[test]
fn the_top_bar_stays_on_one_line_with_several_drives() {
    let _gpu = gpu();
    let mut h = harness(SMALLEST, |app| app.drives = ["C:\\", "D:\\", "E:\\", "F:\\"].map(String::from).to_vec());
    shot(&mut h, "home_four_drives");

    let (first, last) = (h.get_by_label("Browse…").rect(), h.get_by_label("History").rect());
    assert!(last.min.y < first.max.y && last.max.x <= SMALLEST.x, "{first:?} {last:?}");
}

#[test]
fn history_without_a_log_says_so_and_one_that_cannot_be_read_is_reported() {
    let _gpu = gpu();
    let dir = tempfile::tempdir().unwrap();
    let mut h = history_harness(dir.path().join("actions.log"));
    shot(&mut h, "history_empty");

    assert!(h.query_by_label("Nothing has been recorded yet.").is_some());
    h.get_by_label("Close").click();
    h.run();
    assert!(h.state().history.is_none());

    // A folder in the log's place cannot be read as one.
    h.state_mut().log_file = Some(dir.path().into());
    h.get_by_label("History").click();
    h.run();
    assert!(h.state().history.is_none());
    assert!(h.state().error.as_deref().is_some_and(|e| e.contains("cannot read the action log")));
}

/// Stands in for the Recycle Bin, so that no test ever touches the real one.
const FULL_BIN: Bin = Bin { contents: || Ok(BinContents { items: 3, bytes: 1536 }), empty: || Ok(()) };

/// Steps the window until a job on another thread has reported back.
fn wait_for(h: &mut Harness<'_, DeoxApp>, done: impl Fn(&DeoxApp) -> bool) {
    for _ in 0..500 {
        h.step();
        if done(h.state()) {
            // One more frame, so that what arrived is drawn.
            h.step();
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("no answer from the job");
}

#[test]
fn the_recycle_bin_is_emptied_only_after_a_confirmation() {
    let _gpu = gpu();
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("actions.log");
    let mut h = history_harness(log.clone());
    h.state_mut().bin = Some(FULL_BIN);

    h.get_by_label("Empty Recycle Bin…").click();
    wait_for(&mut h, |app| app.confirm_empty.is_some());
    shot(&mut h, "empty_bin_confirm");
    assert!(h.query_by_label_contains("on all drives, will be deleted for good: 3 items (1.5 KB).").is_some());
    assert!(h.query_by_label("This cannot be undone.").is_some());
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().confirm_empty.is_none() && h.state().phase == Phase::Idle);
    assert!(!log.exists(), "nothing was done");

    h.get_by_label("History").click();
    h.run();
    h.get_by_label("Empty Recycle Bin…").click();
    wait_for(&mut h, |app| app.confirm_empty.is_some());
    h.get_by_label("Delete permanently").click();
    wait_for(&mut h, |app| app.notice.is_some());
    shot(&mut h, "empty_bin_done");

    assert!(h.query_by_label("Deleted 3 items (1.5 KB) from the Recycle Bin for good.").is_some());
    assert!(fs::read_to_string(&log).unwrap().contains("\tEMPTIED\t1536\t"));
    assert!(h.state().status.is_empty(), "the start screen does not keep saying it is busy");
    h.get_by_label("Close").click();
    h.run();
    h.get_by_label("History").click();
    h.run();
    assert!(h.query_by_label("Emptied").is_some());
}

#[test]
fn an_empty_recycle_bin_is_not_asked_about() {
    let _gpu = gpu();
    let dir = tempfile::tempdir().unwrap();
    let mut h = history_harness(dir.path().join("actions.log"));
    h.state_mut().bin = Some(Bin { contents: || Ok(BinContents::default()), empty: || panic!("nothing to empty") });

    h.get_by_label("Empty Recycle Bin…").click();
    wait_for(&mut h, |app| app.notice.is_some());

    assert!(h.query_by_label("The Recycle Bin is already empty.").is_some());
    assert!(h.state().confirm_empty.is_none());
}

#[test]
fn a_move_offers_to_empty_the_recycle_bin_and_a_preview_does_not() {
    let _gpu = gpu();
    let report = |outcome| DeleteReport {
        entries: vec![DeleteEntry { path: r"C:\Demo\a.tmp".into(), size: 7, outcome }],
        ..DeleteReport::default()
    };
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("actions.log");
    let mut h = results_harness(WIDE);
    h.state_mut().log_file = Some(log);
    h.state_mut().bin = Some(FULL_BIN);

    h.state_mut().last_delete = Some((report(Outcome::WouldDelete), true));
    h.run();
    assert!(h.query_by_label("Empty Recycle Bin…").is_none());

    h.state_mut().last_delete = Some((report(Outcome::Deleted), false));
    shot(&mut h, "moved_report");
    h.get_by_label("Empty Recycle Bin…").click();
    wait_for(&mut h, |app| app.confirm_empty.is_some());
    assert!(h.state().last_delete.is_none());
    h.get_by_label("Delete permanently").click();
    wait_for(&mut h, |app| app.notice.is_some());

    assert!(h.query_by_label_contains("Scan again to see the new sizes.").is_some());
}

#[test]
fn the_start_screen_fits_the_smallest_window_with_one_drive() {
    let _gpu = gpu();
    let size = egui::vec2(780.0, 520.0);
    let mut h = harness(size, |app| app.drive_space = vec![("C:\\".into(), 500_000_000_000, 200_000_000_000)]);
    shot(&mut h, "home_smallest");
    let last = h.get_by_label("Scan C:").rect();
    assert!(last.max.x <= size.x && last.max.y <= size.y, "every card is on screen: {last:?}");
}
