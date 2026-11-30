use deox_core::path_list::PathList;
use deox_core::report::{Category, Confidence, Finding};
use std::fs;
use std::path::{Path, PathBuf};

fn finding(path: &str) -> Finding {
    Finding {
        path: path.into(),
        size: 1,
        modified: None,
        category: Category::Temp,
        confidence: Confidence::Safe,
        rule: "r".into(),
        reason: "r".into(),
        uninstall: None,
        kept: None,
    }
}

fn list(paths: &[&str]) -> PathList {
    let mut ignored = PathList::default();
    for path in paths {
        ignored.add(Path::new(path)).unwrap();
    }
    ignored
}

#[test]
fn what_is_at_below_or_around_an_ignored_path_is_not_suggested() {
    let ignored = list(&[r"C:\Work\keep", r"C:\Work\proj\node_modules\patched"]);
    let mut findings: Vec<Finding> = [
        r"C:\Work\keep",
        r"c:\WORK\Keep\deep\a.tmp",
        r"C:/Work/keep/b.tmp",
        // Moving this folder would take the ignored one along.
        r"C:\Work\proj\node_modules",
        r"C:\Work\keeper\c.tmp",
        r"C:\Work\other\node_modules",
        r"C:\Work\proj\node_modules-old",
        // An installed program has no path.
        "",
    ]
    .map(finding)
    .into();

    ignored.filter(&mut findings);

    let left: Vec<_> = findings.iter().map(|f| f.path.to_str().unwrap()).collect();
    assert_eq!(left, [r"C:\Work\keeper\c.tmp", r"C:\Work\other\node_modules", r"C:\Work\proj\node_modules-old", ""]);
}

#[test]
fn the_list_survives_saving_and_loading() {
    let dir = tempfile::tempdir().unwrap();
    // The folder for the file may not exist yet.
    let file = dir.path().join("data").join("ignored.txt");
    assert!(PathList::load(&file).unwrap().paths().is_empty());
    let mut ignored = list(&[r"C:\Work\keep", r"D:\Slike i snimci\ćirilica-日本", r"c:\work\KEEP"]);
    assert_eq!(ignored.paths().len(), 2, "the same path in other letters is listed once");

    ignored.save(&file).unwrap();
    assert_eq!(PathList::load(&file).unwrap().paths(), ignored.paths());

    ignored.remove(Path::new(r"C:\Work\keep"));
    ignored.save(&file).unwrap();
    assert_eq!(PathList::load(&file).unwrap().paths(), [PathBuf::from(r"D:\Slike i snimci\ćirilica-日本")]);
}

#[test]
fn a_list_that_cannot_be_read_is_an_error_not_an_empty_list() {
    let dir = tempfile::tempdir().unwrap();
    // A folder where the file should be.
    assert!(PathList::load(dir.path()).is_err());
    let damaged = dir.path().join("ignored.txt");
    fs::write(&damaged, [0xFF, 0xFE, 0xFD]).unwrap();

    let message = format!("{:#}", PathList::load(&damaged).err().expect("should fail"));

    assert!(message.contains("ignored.txt"), "{message}");
}

#[test]
fn an_empty_path_cannot_be_ignored() {
    assert!(PathList::default().add(Path::new("")).is_err());
}
