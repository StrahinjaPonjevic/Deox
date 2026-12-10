use deox_core::empty::find_empty_in;
use deox_core::report::{Category, Confidence, Finding};
use deox_core::scan::{scan, Cancel};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The default temporary folder name starts with a dot, which would hide everything in it.
fn temp_dir() -> tempfile::TempDir {
    tempfile::Builder::new().prefix("deox-").tempdir().unwrap()
}

fn folder(path: &Path) {
    fs::create_dir_all(path).unwrap();
}

fn file(path: &Path, content: &[u8]) {
    folder(path.parent().unwrap());
    fs::write(path, content).unwrap();
}

/// What is offered below `root`, by category, with paths relative to `root`.
fn offered(root: &Path, listed: &[Finding], users: Option<&Path>) -> Vec<(Category, PathBuf)> {
    let index = scan(root, &Cancel::default(), |_, _, _, _| {});
    let found = find_empty_in(&index, listed, users);
    assert!(found.iter().all(|f| f.size == 0 && f.confidence == Confidence::Review));
    let mut found: Vec<_> =
        found.into_iter().map(|f| (f.category, f.path.strip_prefix(root).unwrap().to_path_buf())).collect();
    found.sort_by(|a, b| a.1.cmp(&b.1));
    found
}

#[test]
fn only_the_outermost_empty_folder_and_ordinary_empty_files_are_offered() {
    let dir = temp_dir();
    let root = dir.path();
    folder(&root.join(r"projects\old\a\b"));
    folder(&root.join(r"projects\old\c"));
    file(&root.join(r"projects\kept\notes.txt"), b"x");
    folder(&root.join(r"projects\kept\empty"));
    file(&root.join(r"projects\blank.txt"), b"");
    file(&root.join(r"projects\pkg\__init__.py"), b"");
    file(&root.join(r"projects\.gitkeep"), b"");
    folder(&root.join(r"projects\.cache\empty"));
    folder(&root.join(r"projects\node_modules\left\empty"));

    let found = offered(root, &[], None);

    assert_eq!(
        found,
        [
            (Category::EmptyFile, PathBuf::from(r"projects\blank.txt")),
            (Category::EmptyFolder, PathBuf::from(r"projects\kept\empty")),
            (Category::EmptyFolder, PathBuf::from(r"projects\old")),
        ]
    );
}

#[test]
fn a_folder_with_only_a_junction_in_it_is_not_empty() {
    let dir = temp_dir();
    let root = dir.path();
    folder(&root.join(r"work\target"));
    folder(&root.join(r"work\linked"));
    let status = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(root.join(r"work\linked\to-target"))
        .arg(root.join(r"work\target"))
        .output()
        .unwrap()
        .status;
    assert!(status.success());

    let found = offered(root, &[], None);

    assert_eq!(found, [(Category::EmptyFolder, PathBuf::from(r"work\target"))]);
}

#[test]
fn the_folders_of_a_profile_and_its_app_data_are_left_alone() {
    let dir = temp_dir();
    let users = dir.path();
    let root = users.join("someone");
    folder(&root.join("Music"));
    folder(&root.join(r"AppData\Local\Tool\cache"));
    file(&root.join(r"AppData\Local\Tool\lock"), b"");
    file(&root.join("blank.txt"), b"");
    folder(&root.join(r"Projects\empty"));

    let found = offered(&root, &[], Some(users));

    assert_eq!(found, [(Category::EmptyFolder, PathBuf::from(r"Projects\empty"))]);
}

#[test]
fn what_is_listed_already_is_not_offered_again() {
    let dir = temp_dir();
    let root = dir.path();
    folder(&root.join(r"app\build\debug"));
    file(&root.join(r"logs\old.tmp"), b"");
    let listed = |path: PathBuf| Finding {
        path,
        size: 0,
        modified: None,
        category: Category::DevArtifact,
        confidence: Confidence::Review,
        rule: "r".into(),
        reason: "r".into(),
        uninstall: None,
        kept: None,
    };
    let listed = [listed(root.join(r"app\build")), listed(root.join(r"logs\old.tmp"))];

    // Neither the listed folder, nor what is in it, nor the folders around it.
    assert!(offered(root, &listed, None).is_empty());
}
