use deox_core::delete::{delete, delete_with_progress, launch_uninstaller, read_log, Outcome};
use deox_core::report::{add_duplicates, Category, Confidence, Finding, KeptCopy, Report};
use deox_core::rules::Rules;
use deox_core::scan::{scan, Cancel};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

fn write(path: &Path, content: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

/// A finding that matches the file as it is right now.
fn finding(path: &Path) -> Finding {
    let meta = fs::metadata(path).unwrap();
    Finding {
        path: path.to_path_buf(),
        size: meta.len(),
        modified: meta.modified().ok(),
        category: Category::Temp,
        confidence: Confidence::Safe,
        rule: "test".into(),
        reason: "test".into(),
        uninstall: None,
        kept: None,
    }
}

fn run(findings: &[Finding], dry_run: bool, log: &Path) -> Vec<Outcome> {
    delete(findings, dry_run, log).unwrap().entries.into_iter().map(|e| e.outcome).collect()
}

/// A folder is moved only if its size still matches the scan, so the scan has to count
/// everything the check counts, dot files included.
#[test]
fn a_scanned_folder_with_dot_files_passes_the_unchanged_check() {
    // The default temporary folder name starts with a dot, so rules would offer nothing in it.
    let dir = tempfile::Builder::new().prefix("deox-").tempdir().unwrap();
    let modules = dir.path().join("proj/node_modules");
    write(&modules.join("a/index.js"), b"code");
    write(&modules.join(".package-lock.json"), b"lock");
    write(&modules.join(".bin/a.cmd"), b"shim");
    let rules = Rules::from_toml(
        "[[rule]]\nname = \"R\"\ncategory = \"DevArtifact\"\nconfidence = \"Review\"\nkind = \"dir\"\n\
         path_glob = \"**/node_modules\"\nreason = \"x\"\n",
    )
    .unwrap();
    let index = scan(dir.path(), &Cancel::default(), |_, _, _, _| {});

    let findings = rules.evaluate(&index, SystemTime::now());

    assert_eq!(run(&findings, true, &dir.path().join("actions.log")), vec![Outcome::WouldDelete]);
}

/// The Recycle Bin reports long paths, while a temp folder may be given by its short 8.3 name.
fn long(path: &Path) -> PathBuf {
    let canonical = fs::canonicalize(path).unwrap();
    PathBuf::from(canonical.to_string_lossy().trim_start_matches(r"\\?\"))
}

/// Removes this test's files from the Recycle Bin again, and nothing else.
struct BinCleanup<'a>(&'a Path);

impl Drop for BinCleanup<'_> {
    fn drop(&mut self) {
        if let Ok(items) = trash::os_limited::list() {
            let dir = long(self.0);
            let ours: Vec<_> = items.into_iter().filter(|i| i.original_parent.starts_with(&dir)).collect();
            if let Err(e) = trash::os_limited::purge_all(ours) {
                eprintln!("could not clean the Recycle Bin: {e}");
            }
        }
    }
}

fn in_recycle_bin(dir: &Path, name: &str) -> bool {
    trash::os_limited::list()
        .unwrap()
        .iter()
        .any(|i| i.original_parent.starts_with(long(dir)) && i.name.to_string_lossy() == name)
}

#[test]
fn file_goes_to_the_recycle_bin() {
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = BinCleanup(dir.path());
    let file = dir.path().join("old.tmp");
    write(&file, b"data");
    let findings = [finding(&file)];

    let outcomes = run(&findings, false, &dir.path().join("actions.log"));

    assert_eq!(outcomes, vec![Outcome::Deleted]);
    assert!(!file.exists());
    assert!(in_recycle_bin(dir.path(), "old.tmp"));
}

#[test]
fn folder_goes_to_the_recycle_bin() {
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = BinCleanup(dir.path());
    let folder = dir.path().join("node_modules");
    write(&folder.join("a/x.js"), b"12345");
    write(&folder.join("y.js"), b"123");
    let mut f = finding(&folder);
    f.size = 8;
    f.modified = None;
    f.category = Category::DevArtifact;

    let outcomes = run(&[f], false, &dir.path().join("actions.log"));

    assert_eq!(outcomes, vec![Outcome::Deleted]);
    assert!(!folder.exists());
}

#[test]
fn folder_that_changed_since_the_scan_is_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("node_modules");
    write(&folder.join("x.js"), b"12345");
    let mut f = finding(&folder);
    f.size = 5;
    f.modified = None;
    write(&folder.join("new.js"), b"added later");

    assert_eq!(run(&[f], false, &dir.path().join("actions.log")), vec![Outcome::Changed]);
    assert!(folder.join("x.js").exists());
}

#[test]
fn folder_that_cannot_be_read_completely_is_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("node_modules");
    write(&folder.join("x.js"), b"12345");
    let locked = folder.join("locked");
    fs::create_dir(&locked).unwrap();
    // Only the readable part adds up to the expected size.
    let mut f = finding(&folder);
    f.size = 5;
    f.modified = None;
    let icacls = |args: &[&str]| Command::new("icacls").arg(&locked).args(args).output().unwrap().status.success();
    assert!(icacls(&["/deny", "*S-1-1-0:(R)"]));

    let outcomes = run(&[f], true, &dir.path().join("actions.log"));

    assert!(icacls(&["/remove:d", "*S-1-1-0"]));
    assert_eq!(outcomes, vec![Outcome::Changed]);
}

#[test]
fn protected_path_is_refused_even_when_listed() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("placeholder"), b"x");
    let mut f = finding(&dir.path().join("placeholder"));
    f.path = PathBuf::from(r"C:\Windows\System32\deox-test-nonexistent.dll");

    assert_eq!(run(&[f], false, &dir.path().join("actions.log")), vec![Outcome::Protected]);
}

#[test]
fn file_changed_after_the_scan_is_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.tmp");
    write(&file, b"before");
    let f = finding(&file);
    write(&file, b"changed after the scan");

    assert_eq!(run(&[f], false, &dir.path().join("actions.log")), vec![Outcome::Changed]);
    assert!(file.exists());
}

#[test]
fn missing_file_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("gone.tmp");
    write(&file, b"x");
    let f = finding(&file);
    fs::remove_file(&file).unwrap();

    assert_eq!(run(&[f], false, &dir.path().join("actions.log")), vec![Outcome::Missing]);
}

#[test]
fn junction_is_never_followed_or_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("target");
    write(&target.join("keep.txt"), b"x");
    let link = dir.path().join("link");
    let ok = Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&link).arg(&target).output().unwrap().status;
    assert!(ok.success());
    let mut f = finding(&target);
    f.path = link;

    assert_eq!(run(&[f], false, &dir.path().join("actions.log")), vec![Outcome::Changed]);
    assert!(target.join("keep.txt").exists());
}

#[test]
fn dry_run_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.tmp");
    write(&file, b"data");
    let log = dir.path().join("actions.log");

    let outcomes = run(&[finding(&file)], true, &log);

    assert_eq!(outcomes, vec![Outcome::WouldDelete]);
    assert!(file.exists());
    assert!(!log.exists());
}

/// A spare copy may go only while the copy it duplicates is there as scanned and stays.
#[test]
fn a_spare_copy_stays_when_the_kept_one_is_at_risk() {
    let dir = tempfile::tempdir().unwrap();
    let (kept, spare) = (dir.path().join("folder/kept.bin"), dir.path().join("spare.bin"));
    write(&kept, b"same");
    write(&spare, b"same");
    let log = dir.path().join("actions.log");
    let modified = fs::metadata(&kept).unwrap().modified().ok();
    let copy = Finding {
        category: Category::Duplicate,
        kept: Some(KeptCopy { path: kept.clone(), modified, protected: false }),
        ..finding(&spare)
    };
    let alone = std::slice::from_ref(&copy);

    assert_eq!(run(alone, true, &log), [Outcome::WouldDelete]);

    let listed_too = [finding(&kept), copy.clone()];
    assert_eq!(run(&listed_too, true, &log), [Outcome::WouldDelete, Outcome::KeptCopy]);

    let folder = Finding { path: dir.path().join("folder"), size: 4, ..finding(&kept) };
    assert_eq!(run(&[copy.clone(), folder], true, &log), [Outcome::KeptCopy, Outcome::WouldDelete]);

    write(&kept, b"other content");
    assert_eq!(run(alone, true, &log), [Outcome::KeptCopy]);

    fs::remove_file(&kept).unwrap();
    assert_eq!(run(alone, false, &log), [Outcome::KeptCopy]);
    assert!(spare.exists());
    assert_eq!(read_log(&log).unwrap().entries[0].outcome, Some(Outcome::KeptCopy));
}

#[test]
fn installed_programs_are_never_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("program.exe");
    write(&file, b"x");
    let mut f = finding(&file);
    f.category = Category::Bloatware;
    f.confidence = Confidence::Info;

    assert_eq!(run(&[f], false, &dir.path().join("actions.log")), vec![Outcome::NotDeletable]);
    assert!(file.exists());
}

#[test]
fn every_action_is_logged_with_path_size_and_time() {
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = BinCleanup(dir.path());
    let file = dir.path().join("logged.tmp");
    write(&file, b"12345");
    let missing = dir.path().join("missing.tmp");
    write(&missing, b"x");
    let findings = [finding(&file), finding(&missing)];
    fs::remove_file(&missing).unwrap();
    let log = dir.path().join("logs/actions.log");

    delete(&findings, false, &log).unwrap();
    let text = fs::read_to_string(&log).unwrap();
    let (pending, lines): (Vec<&str>, Vec<&str>) = text.lines().partition(|l| l.contains("\tPENDING\t"));

    assert_eq!(pending.len(), 1);
    assert!(pending[0].ends_with(&*file.to_string_lossy()));
    assert_eq!(lines.len(), 2);
    let fields: Vec<&str> = lines[0].split('\t').collect();
    assert_eq!(fields.len(), 4);
    assert!(fields[0].contains('T') && fields[0].ends_with('Z'), "{}", fields[0]);
    assert_eq!(fields[1], "DELETED");
    assert_eq!(fields[2], "5");
    assert_eq!(fields[3], file.to_string_lossy());
    assert!(lines[1].contains("SKIPPED") && lines[1].contains("missing.tmp"));

    let read = read_log(&log).unwrap();
    let entries: Vec<_> = read.entries.iter().map(|e| (e.outcome.clone(), e.size, e.path.clone())).collect();
    // Newest first, and the announced move is one entry with its result.
    assert_eq!(entries, [(Some(Outcome::Missing), 1, missing), (Some(Outcome::Deleted), 5, file)]);
    assert_eq!(read.unreadable, 0);
}

#[test]
fn the_log_shows_interrupted_moves_and_counts_damaged_lines() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("actions.log");
    assert!(read_log(&log).unwrap().entries.is_empty(), "no log yet is an empty one");
    let mut text = String::from(
        "t1\tPENDING\t10\tC:\\cut off\n\
         t2\tSKIPPED:missing\t10\tC:\\cut off\n\
         t3\tPENDING\t20\tC:\\retried\n\
         t4\tPENDING\t20\tC:\\retried\n\
         t5\tFAILED:in use\t20\tC:\\retried\n\
         t6\tDELETED\t30\tC:\\before announcements\n\
         t7\tDELETED\t1\tC:\\halft8\tPENDING\t1\tC:\\next\n\
         not a log line\n\
         t9\tDELETED\tmany\tC:\\x\n",
    )
    .into_bytes();
    // Bytes that are not UTF-8 must not keep the rest of the log from being read.
    text.extend_from_slice(b"t10\tDELETED\t4\tC:\\\xff\n");
    fs::write(&log, text).unwrap();

    let read = read_log(&log).unwrap();

    let entries: Vec<_> = read.entries.iter().map(|e| (e.time.as_str(), e.outcome.clone())).collect();
    assert_eq!(
        entries,
        [
            ("t10", Some(Outcome::Deleted)),
            ("t6", Some(Outcome::Deleted)),
            ("t5", Some(Outcome::Failed("in use".into()))),
            // The earlier of two announcements never got a result.
            ("t3", None),
            ("t2", Some(Outcome::Missing)),
            // A later skip of the same path does not settle an interrupted move.
            ("t1", None),
        ]
    );
    assert_eq!(read.unreadable, 3);
}

#[test]
fn a_log_that_cannot_be_read_is_an_error() {
    let dir = tempfile::tempdir().unwrap();

    assert!(read_log(dir.path()).is_err());
}

#[test]
fn a_cancelled_run_still_logs_what_it_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let paths = ["first.tmp", "gone.tmp", "last.tmp"].map(|name| dir.path().join(name));
    paths.iter().for_each(|path| write(path, b"data"));
    let findings: Vec<_> = paths.iter().map(|path| finding(path)).collect();
    fs::remove_file(&paths[1]).unwrap();
    let log = dir.path().join("actions.log");
    let cancel = Cancel::default();

    // The skip is settled while the file before it still waits to be moved.
    let report = delete_with_progress(&findings, false, &log, &|_, _| cancel.cancel(), &cancel).unwrap();

    assert!(report.cancelled && paths[0].exists());
    let read = read_log(&log).unwrap();
    let entries: Vec<_> = read.entries.into_iter().map(|e| (e.outcome, e.path)).collect();
    assert_eq!(entries, [(Some(Outcome::Missing), paths[1].clone())]);
}

#[test]
fn nothing_is_deleted_if_the_log_cannot_be_written() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.tmp");
    write(&file, b"data");
    let blocker = dir.path().join("blocker");
    write(&blocker, b"a file, not a folder");

    let result = delete(&[finding(&file)], false, &blocker.join("actions.log"));

    assert!(result.is_err());
    assert!(file.exists());
}

#[test]
fn only_programs_can_launch_an_uninstaller() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.tmp");
    write(&file, b"x");
    let mut plain = finding(&file);
    plain.uninstall = Some("cmd /C exit".into());
    let mut no_command = finding(&file);
    no_command.category = Category::Bloatware;
    no_command.confidence = Confidence::Info;

    assert!(launch_uninstaller(&plain).is_err());
    assert!(launch_uninstaller(&no_command).is_err());
}

#[test]
fn report_groups_by_category_and_sums_sizes() {
    let make = |category, size| Finding { category, size, ..finding_stub() };
    let report = Report::new(vec![
        make(Category::Temp, 100),
        make(Category::AppCache, 5000),
        make(Category::Temp, 300),
        make(Category::DevArtifact, 20),
    ]);

    let groups = report.groups();

    assert_eq!(report.total_size(), 5420);
    assert_eq!(groups.len(), 3);
    assert_eq!(groups[0].category, Category::AppCache);
    assert_eq!(groups[1].category, Category::Temp);
    assert_eq!(groups[1].total_size, 400);
    assert_eq!(groups[1].items.iter().map(|(_, f)| f.size).collect::<Vec<_>>(), vec![300, 100]);
    assert_eq!(groups[1].items.iter().map(|(i, _)| *i).collect::<Vec<_>>(), vec![2, 0]);
}

#[test]
fn report_lists_duplicates_after_larger_groups() {
    let make = |category, size| Finding { category, size, ..finding_stub() };
    let report = Report::new(vec![make(Category::Duplicate, 9000), make(Category::Temp, 100)]);

    let order: Vec<_> = report.groups().iter().map(|g| g.category).collect();

    assert_eq!(order, vec![Category::Temp, Category::Duplicate]);
}

fn finding_stub() -> Finding {
    Finding {
        path: PathBuf::from("x"),
        size: 0,
        modified: None,
        category: Category::Temp,
        confidence: Confidence::Safe,
        rule: "r".into(),
        reason: "r".into(),
        uninstall: None,
        kept: None,
    }
}

#[test]
fn cancelled_run_leaves_unhandled_items_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = BinCleanup(dir.path());
    let file = dir.path().join("kept.tmp");
    write(&file, b"keep");
    let cancel = Cancel::default();
    cancel.cancel();

    let report = delete_with_progress(&[finding(&file)], false, &dir.path().join("actions.log"), &|_, _| {}, &cancel).unwrap();

    assert!(report.cancelled);
    assert_eq!(report.not_attempted, 1);
    assert!(report.entries.is_empty());
    assert!(file.exists());
}

#[test]
fn an_old_large_file_that_is_also_a_spare_copy_is_listed_once() {
    let listed = |path: &str, category| Finding { path: path.into(), category, ..finding_stub() };
    let mut findings = vec![
        listed(r"C:\a\kept.iso", Category::OldLarge),
        listed(r"C:\a\copy.iso", Category::OldLarge),
        listed(r"C:\t\copy.tmp", Category::Temp),
    ];
    let copies =
        vec![listed(r"C:\a\copy.iso", Category::Duplicate), listed(r"C:\t\copy.tmp", Category::Duplicate)];

    add_duplicates(&mut findings, copies);

    let result: Vec<_> = findings.iter().map(|f| (f.path.to_str().unwrap(), f.category)).collect();
    assert_eq!(
        result,
        [
            (r"C:\a\kept.iso", Category::OldLarge),
            (r"C:\t\copy.tmp", Category::Temp),
            (r"C:\a\copy.iso", Category::Duplicate),
            (r"C:\t\copy.tmp", Category::Duplicate),
        ]
    );
}
