//! Folders of Windows and of programs are measured, and nothing in them is offered.
//!
//! A test binary of its own: it points `ProgramData` at a temporary folder, which has to happen
//! before the protected zones are first read.

use deox_core::dupes::find_duplicates;
use deox_core::rules::Rules;
use deox_core::scan::{scan, Cancel};
use std::fs;
use std::path::PathBuf;
use std::time::SystemTime;

#[test]
fn system_folders_are_scanned_but_nothing_in_them_is_offered() {
    // The default temporary folder name starts with a dot, which would hide everything in it.
    let dir = tempfile::Builder::new().prefix("deox-").tempdir().unwrap();
    let long = fs::canonicalize(dir.path()).unwrap();
    let root = PathBuf::from(long.to_string_lossy().trim_start_matches(r"\\?\"));
    let system = root.join("ProgramData");
    std::env::set_var("ProgramData", &system);
    let ours = [root.join("a.txt"), root.join("b.txt")];
    let theirs = [system.join(r"Vendor\c.txt"), system.join(r"Vendor\node_modules\d.txt")];
    for path in ours.iter().chain(&theirs) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"same content").unwrap();
    }

    let index = scan(&root, &Cancel::default(), |_, _, _, _| {});

    assert_eq!(index.files.len(), 4, "every file takes space and is measured");

    let duplicates = find_duplicates(&index, &Cancel::default(), 1, &|_, _, _| {});
    assert_eq!(duplicates.groups.len(), 1);
    let mut compared: Vec<_> = duplicates.groups[0].files.iter().map(|f| f.path.clone()).collect();
    compared.sort();
    assert_eq!(compared, ours, "a program's own copy is not even compared");

    let rules = Rules::from_toml(
        "[[rule]]\nname = \"F\"\ncategory = \"Temp\"\nconfidence = \"Safe\"\npath_glob = \"**/*.txt\"\nreason = \"x\"\n\
         [[rule]]\nname = \"D\"\ncategory = \"DevArtifact\"\nconfidence = \"Review\"\nkind = \"dir\"\n\
         path_glob = \"**/node_modules\"\nreason = \"x\"\n",
    )
    .unwrap();
    let mut offered: Vec<_> = rules.evaluate(&index, SystemTime::now()).into_iter().map(|f| f.path).collect();
    offered.sort();
    assert_eq!(offered, ours, "even a rule that matches offers nothing there");

    // Choosing a system folder itself changes nothing: its own files are not read either.
    fs::write(system.join(r"Vendor\e.txt"), b"same content").unwrap();
    let inside = scan(&system.join("Vendor"), &Cancel::default(), |_, _, _, _| {});
    assert!(find_duplicates(&inside, &Cancel::default(), 1, &|_, _, _| {}).groups.is_empty());
}
