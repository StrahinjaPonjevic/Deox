use deox_core::dupes::{find_duplicates, Duplicates};
use deox_core::report::{Category, Confidence};
use deox_core::scan::{scan, Cancel};
use std::fs;
use std::path::Path;

fn write(path: &Path, content: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

/// The default temporary folder name starts with a dot, which would hide everything in it.
fn temp_dir() -> tempfile::TempDir {
    tempfile::Builder::new().prefix("deox-").tempdir().unwrap()
}

fn find(dir: &Path) -> Duplicates {
    let cancel = Cancel::default();
    find_duplicates(&scan(dir, &cancel, |_, _, _, _| {}), &cancel, 1, &|_, _, _| {})
}

#[test]
fn identical_files_are_grouped() {
    let dir = temp_dir();
    write(&dir.path().join("a.txt"), b"same content");
    write(&dir.path().join("sub/b.txt"), b"same content");

    let dupes = find(dir.path());

    assert_eq!(dupes.groups.len(), 1);
    assert_eq!(dupes.groups[0].files.len(), 2);
    assert_eq!(dupes.groups[0].size, 12);
}

#[test]
fn copies_under_dot_names_are_left_to_their_tools() {
    let dir = temp_dir();
    write(&dir.path().join("a.txt"), b"same content");
    write(&dir.path().join(".git/objects/b"), b"same content");
    write(&dir.path().join("sub/.hidden"), b"same content");

    assert!(find(dir.path()).groups.is_empty());

    // Choosing the dot folder itself changes nothing.
    write(&dir.path().join(".git/objects/c"), b"same content");
    assert!(find(&dir.path().join(".git")).groups.is_empty());
    assert!(find(&dir.path().join(".git/objects")).groups.is_empty());
}

/// A copy in the Recycle Bin is gone once the bin is emptied, so it must never be the one kept.
#[test]
fn copies_in_the_recycle_bin_are_not_compared() {
    let dir = temp_dir();
    write(&dir.path().join("$Recycle.Bin/S-1-5-21/$R1.txt"), b"same content");
    write(&dir.path().join("real.txt"), b"same content");

    assert!(find(dir.path()).groups.is_empty());
    assert!(find(&dir.path().join("$Recycle.Bin")).groups.is_empty());
}

#[test]
fn same_name_or_size_with_different_content_is_not_a_duplicate() {
    let dir = temp_dir();
    write(&dir.path().join("x/report.txt"), b"content one");
    write(&dir.path().join("y/report.txt"), b"content two");

    assert!(find(dir.path()).groups.is_empty());
}

#[test]
fn files_differing_only_after_the_first_64_kib_are_not_grouped() {
    let dir = temp_dir();
    let mut a = vec![7u8; 100_000];
    let mut b = a.clone();
    a[99_999] = 1;
    b[99_999] = 2;
    write(&dir.path().join("a.bin"), &a);
    write(&dir.path().join("b.bin"), &b);
    write(&dir.path().join("c.bin"), &a);

    let dupes = find(dir.path());

    assert_eq!(dupes.groups.len(), 1);
    assert_eq!(dupes.groups[0].files.len(), 2);
}

#[test]
fn empty_files_are_ignored() {
    let dir = temp_dir();
    write(&dir.path().join("a"), b"");
    write(&dir.path().join("b"), b"");

    assert!(find(dir.path()).groups.is_empty());
}

#[test]
fn hard_links_are_not_duplicates() {
    let dir = temp_dir();
    write(&dir.path().join("a.txt"), b"linked");
    fs::hard_link(dir.path().join("a.txt"), dir.path().join("b.txt")).unwrap();
    assert!(find(dir.path()).groups.is_empty());

    write(&dir.path().join("c.txt"), b"linked");
    let dupes = find(dir.path());
    assert_eq!(dupes.groups.len(), 1);
    assert_eq!(dupes.groups[0].files.len(), 2);
}

#[test]
fn at_least_one_copy_always_remains() {
    let dir = temp_dir();
    for name in ["a", "b", "c"] {
        write(&dir.path().join(name), b"three copies");
    }

    let dupes = find(dir.path());
    let group = &dupes.groups[0];
    let findings = group.findings();

    assert_eq!(findings.len(), 2);
    assert!(findings.iter().all(|f| f.path != group.files[0].path));
    assert!(findings.iter().all(|f| f.category == Category::Duplicate && f.confidence == Confidence::Review));
    assert!(findings.iter().all(|f| f.size == 12 && !f.reason.is_empty()));
    let kept = &group.files[0];
    assert!(findings.iter().all(|f| f.kept.as_ref().is_some_and(|k| k.path == kept.path && k.modified == kept.modified)));
}

#[test]
fn unreadable_file_is_reported_not_fatal() {
    let dir = temp_dir();
    write(&dir.path().join("a"), b"data");
    write(&dir.path().join("b"), b"data");
    write(&dir.path().join("c"), b"data");
    let cancel = Cancel::default();
    let index = scan(dir.path(), &cancel, |_, _, _, _| {});
    fs::remove_file(dir.path().join("c")).unwrap();

    let dupes = find_duplicates(&index, &cancel, 1, &|_, _, _| {});

    assert_eq!(dupes.errors.len(), 1);
    assert_eq!(dupes.groups[0].files.len(), 2);
}

#[test]
fn cancelled_search_returns_no_groups() {
    let dir = temp_dir();
    write(&dir.path().join("a"), b"data");
    write(&dir.path().join("b"), b"data");
    let index = scan(dir.path(), &Cancel::default(), |_, _, _, _| {});
    let cancel = Cancel::default();
    cancel.cancel();

    let dupes = find_duplicates(&index, &cancel, 1, &|_, _, _| {});

    assert!(dupes.cancelled);
    assert!(dupes.groups.is_empty());
}

#[test]
fn files_below_the_minimum_size_are_ignored() {
    let dir = temp_dir();
    write(&dir.path().join("small_a"), &[1u8; 100]);
    write(&dir.path().join("small_b"), &[1u8; 100]);
    write(&dir.path().join("big_a"), &[2u8; 5000]);
    write(&dir.path().join("big_b"), &[2u8; 5000]);
    let cancel = Cancel::default();
    let index = scan(dir.path(), &cancel, |_, _, _, _| {});

    let dupes = find_duplicates(&index, &cancel, 1000, &|_, _, _| {});

    assert_eq!(dupes.groups.len(), 1);
    assert_eq!(dupes.groups[0].size, 5000);
}

#[test]
fn progress_is_reported_for_every_phase() {
    let dir = temp_dir();
    write(&dir.path().join("a"), b"data");
    write(&dir.path().join("b"), b"data");
    let cancel = Cancel::default();
    let index = scan(dir.path(), &cancel, |_, _, _, _| {});
    let seen = std::sync::Mutex::new(Vec::new());

    find_duplicates(&index, &cancel, 1, &|stage, done, total| {
        seen.lock().unwrap().push((stage.to_string(), done, total));
    });

    let seen = seen.into_inner().unwrap();
    for stage in ["Comparing file beginnings", "Checking for hard links", "Comparing whole files"] {
        assert!(seen.iter().any(|(s, done, total)| s == stage && done == total && *total == 2), "{stage}: {seen:?}");
    }
}

#[test]
fn a_paused_search_waits_until_it_is_resumed() {
    let dir = temp_dir();
    write(&dir.path().join("a.txt"), b"same content");
    write(&dir.path().join("b.txt"), b"same content");
    let index = scan(dir.path(), &Cancel::default(), |_, _, _, _| {});
    let cancel = Cancel::default();
    cancel.pause();

    std::thread::scope(|threads| {
        let search = threads.spawn(|| find_duplicates(&index, &cancel, 1, &|_, _, _| {}));
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(!search.is_finished());

        cancel.resume();

        assert_eq!(search.join().unwrap().groups.len(), 1);
    });
}
