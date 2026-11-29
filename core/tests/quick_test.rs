use deox_core::quick::{areas, quick_areas};
use deox_core::rules::Rules;
use deox_core::scan::{scan_parts, Cancel, Index};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// A temporary folder in its real spelling, with a name that does not start with a dot.
fn temp() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::Builder::new().prefix("deox-").tempdir().unwrap();
    let long = fs::canonicalize(dir.path()).unwrap();
    let real = PathBuf::from(long.to_string_lossy().trim_start_matches(r"\\?\"));
    (dir, real)
}

fn write(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, b"x").unwrap();
}

fn drive(path: &Path) -> PathBuf {
    path.ancestors().last().unwrap().into()
}

fn scan(root: &Path, folders: &[PathBuf]) -> Index {
    scan_parts(root, folders, &Cancel::default(), |_, _, _, _| {}, |_| {})
}

#[test]
fn only_the_chosen_folders_are_read_and_their_paths_are_exact() {
    let (_dir, root) = temp();
    let (caches, deep) = (root.join("caches"), root.join(r"a\b\deep"));
    for path in [caches.join("one.bin"), deep.join(r"sub\two.bin"), root.join("beside.bin"), root.join(r"a\b\skip.bin")] {
        write(&path);
    }

    let index = scan(&root, &[caches.clone(), deep.clone()]);

    let mut found: Vec<_> = index.files.iter().map(|f| index.file_path(f)).collect();
    found.sort();
    assert_eq!(found, [deep.join(r"sub\two.bin"), caches.join("one.bin")]);
    assert!(index.errors.is_empty());
}

#[test]
fn a_link_given_as_a_chosen_folder_is_not_followed() {
    let (_dir, root) = temp();
    write(&root.join(r"outside\secret.bin"));
    let link = root.join("link");
    let mut mklink = std::process::Command::new("cmd");
    mklink.args(["/C", "mklink", "/J"]).arg(&link).arg(root.join("outside"));
    assert!(mklink.output().unwrap().status.success());

    assert!(scan(&root, &[link]).files.is_empty());
}

#[test]
fn folders_are_grouped_by_drive_without_repeats() {
    let (_dir, root) = temp();
    for folder in [r"a\inside", "ab", "c"] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    let given = [r"c", r"a\inside", "a", "ab", "A", "missing"].map(|f| root.join(f)).to_vec();

    let grouped = areas(given);

    assert_eq!(grouped.len(), 1);
    assert_eq!(grouped[0].root, drive(&root));
    assert_eq!(grouped[0].folders, ["a", "ab", "c"].map(|f| root.join(f)));
}

#[test]
fn a_quick_scan_reads_temporary_files_and_app_data_once() {
    let areas = quick_areas();
    let folders: Vec<&PathBuf> = areas.iter().flat_map(|a| &a.folders).collect();
    let local = fs::canonicalize(std::env::var_os("LOCALAPPDATA").unwrap()).unwrap();
    let local = PathBuf::from(local.to_string_lossy().trim_start_matches(r"\\?\"));

    assert!(folders.contains(&&local));
    // The temporary folder usually lies inside it, and is then not read a second time.
    for (i, a) in folders.iter().enumerate() {
        assert!(folders.iter().enumerate().all(|(j, b)| i == j || !a.starts_with(b)), "{a:?} is read twice");
    }
}

#[test]
fn a_folder_is_not_judged_unless_what_lies_around_it_was_read() {
    let (_dir, root) = temp();
    let start = root.join("start");
    write(&start.join(r"project\target\app.exe"));
    let rules = Rules::from_toml(
        "[[rule]]\nname = \"any\"\ncategory = \"DevArtifact\"\nconfidence = \"Review\"\nkind = \"dir\"\n\
         path_glob = \"**/{start,project,target}\"\nreason = \"x\"\n",
    )
    .unwrap();
    let offered = |index: &Index| {
        // The temporary folder is not below a folder the rule names, so only these can match.
        rules.evaluate(index, SystemTime::now()).into_iter().map(|f| f.path).collect::<Vec<_>>()
    };

    // The chosen folder matches, and so would a folder above it: neither is known well enough.
    // What lies inside the chosen folder is.
    assert_eq!(offered(&scan(&root, std::slice::from_ref(&start))), [start.join("project")]);
    // Everything below the root was read, so the outermost folder below it is offered.
    assert_eq!(offered(&scan(&root, std::slice::from_ref(&root))), std::slice::from_ref(&start));
}
