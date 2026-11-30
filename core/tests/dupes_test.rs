use deox_core::delete::{delete, Outcome};
use deox_core::dupes::{find_duplicates, keep_by, keep_references, keep_this, Duplicates, Keep};
use deox_core::path_list::PathList;
use deox_core::report::{Category, Confidence, Finding, KeptCopy};
use deox_core::scan::{scan, Cancel};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, SystemTime};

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

/// Reading a file that is only in cloud storage would download it. The offline attribute, the one
/// such mark that can be set by hand, stands in for the others.
#[test]
fn files_whose_contents_are_elsewhere_are_not_read() {
    let dir = temp_dir();
    write(&dir.path().join("a.txt"), b"same content");
    write(&dir.path().join("b.txt"), b"same content");
    let mark = |flag: &str| {
        let status = Command::new("attrib").arg(flag).arg(dir.path().join("b.txt")).status().unwrap();
        assert!(status.success());
    };

    mark("+O");
    assert!(find(dir.path()).groups.is_empty());

    mark("-O");
    assert_eq!(find(dir.path()).groups.len(), 1, "once it is here, it is compared");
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

/// A spare copy as a search reports it; times are seconds after 1970.
fn spare(path: &str, time: u64, kept: (&str, u64)) -> Finding {
    let at = |seconds| Some(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds));
    Finding {
        path: path.into(),
        size: 10,
        modified: at(time),
        category: Category::Duplicate,
        confidence: Confidence::Review,
        rule: "Duplicate files".into(),
        reason: String::new(),
        uninstall: None,
        kept: Some(KeptCopy { path: kept.0.into(), modified: at(kept.1), protected: false }),
    }
}

/// Each spare copy with the copy it duplicates.
fn pairs(findings: &[Finding]) -> Vec<(&str, &str)> {
    let mut pairs: Vec<_> = findings
        .iter()
        .filter_map(|f| Some((f.path.to_str()?, f.kept.as_ref()?.path.to_str()?)))
        .collect();
    pairs.sort();
    pairs
}

#[test]
fn another_copy_can_be_kept_and_the_rest_may_still_be_moved() {
    let dir = temp_dir();
    for (age, name) in [(30, "a"), (20, "b"), (10, "c")] {
        write(&dir.path().join(name), b"three copies");
        let file = fs::File::options().write(true).open(dir.path().join(name)).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(age * 86_400)).unwrap();
    }
    let mut findings = find(dir.path()).groups[0].findings();
    let [a, b, c] = ["a", "b", "c"].map(|name| dir.path().join(name));
    assert!(findings.iter().all(|f| f.kept.as_ref().unwrap().path == a), "the oldest to begin with");

    let swaps = keep_this(&mut findings, &c);

    assert_eq!(swaps, [(c.clone(), a.clone())]);
    let mut spares: Vec<_> = findings.iter().map(|f| f.path.clone()).collect();
    spares.sort();
    assert_eq!(spares, [a, b]);
    assert!(findings.iter().all(|f| f.kept.as_ref().unwrap().path == c && f.reason.ends_with("c")));
    // The check made before a move agrees: what each copy now relies on is what is on disk.
    let report = delete(&findings, true, &dir.path().join("actions.log")).unwrap();
    assert!(report.entries.iter().all(|e| e.outcome == Outcome::WouldDelete));
}

#[test]
fn a_protected_copy_that_makes_way_is_never_offered() {
    let mut findings = vec![spare(r"C:\b", 2, (r"C:\a", 1)), spare(r"C:\c", 3, (r"C:\a", 1))];
    findings.iter_mut().for_each(|f| f.kept.as_mut().unwrap().protected = true);

    assert!(keep_this(&mut findings, Path::new(r"C:\c")).is_empty(), "nothing became spare");

    assert_eq!(pairs(&findings), [(r"C:\b", r"C:\c")]);
    assert!(!findings[0].kept.as_ref().unwrap().protected);
}

#[test]
fn one_choice_picks_the_kept_copy_of_every_group() {
    let first = (r"C:\x\long name.bin", 1);
    let mut protected = spare(r"C:\y\spare.bin", 9, (r"C:\y\p.bin", 5));
    protected.kept.as_mut().unwrap().protected = true;
    let mut findings = vec![spare(r"C:\x\b.bin", 3, first), spare(r"C:\x\cc.bin", 2, first), protected];

    keep_by(&mut findings, Keep::Newest);
    assert_eq!(
        pairs(&findings),
        [(r"C:\x\cc.bin", r"C:\x\b.bin"), (r"C:\x\long name.bin", r"C:\x\b.bin"), (r"C:\y\spare.bin", r"C:\y\p.bin")]
    );

    assert!(keep_by(&mut findings, Keep::ShortestPath).iter().all(|(kept, _)| kept.ends_with("b.bin")));
    assert!(keep_by(&mut findings, Keep::Newest).is_empty(), "nothing changes when the choice already holds");

    keep_by(&mut findings, Keep::Oldest);
    assert_eq!(pairs(&findings)[0], (r"C:\x\b.bin", r"C:\x\long name.bin"));
}

#[test]
fn a_reference_folder_keeps_its_copy_and_offers_nothing() {
    let outside = (r"C:\Downloads\a.zip", 1);
    let listed = |path: &str, category| Finding { category, kept: None, ..spare(path, 1, outside) };
    let mut findings = vec![
        spare(r"C:\Archive\Originals\b.zip", 2, outside),
        spare(r"C:\Archive\Originals\c.zip", 3, outside),
        spare(r"C:\Temp\d.zip", 4, outside),
        listed(r"C:\Downloads\a.zip", Category::OldLarge),
        listed(r"C:\Archive\Originals\old.tmp", Category::Temp),
        // Moving this folder would take the reference folder along.
        listed(r"C:\Archive", Category::DevArtifact),
        listed(r"C:\Temp\other.tmp", Category::Temp),
    ];
    let mut references = PathList::default();
    references.add(Path::new(r"c:\archive\ORIGINALS")).unwrap();

    keep_references(&mut findings, &references);

    let b = r"C:\Archive\Originals\b.zip";
    assert_eq!(pairs(&findings), [(r"C:\Downloads\a.zip", b), (r"C:\Temp\d.zip", b)]);
    assert_eq!(findings.len(), 3, "besides them only the temporary file elsewhere");
    assert!(keep_by(&mut findings, Keep::Newest).is_empty(), "the reference copy stays the kept one");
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
