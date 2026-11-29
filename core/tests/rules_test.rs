use deox_core::report::{Category, Confidence};
use deox_core::rules::Rules;
use deox_core::scan::{Index, IndexBuilder};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

const DAY: u64 = 86_400;

fn now() -> SystemTime {
    SystemTime::now()
}

fn days_ago(days: u64) -> Option<SystemTime> {
    Some(now() - Duration::from_secs(days * DAY))
}

/// Path, size and age in days.
type File = (PathBuf, u64, u64);

fn file(path: impl Into<PathBuf>, size: u64, age_days: u64) -> File {
    (path.into(), size, age_days)
}

fn index(files: Vec<File>) -> Index {
    let mut builder = IndexBuilder::new(r"C:\");
    for (path, size, age_days) in files {
        builder.file(&path, size, days_ago(age_days));
    }
    builder.finish()
}

fn env(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} is not set")))
}

/// The scanner reports long paths, while `%TEMP%` may hold a short 8.3 name.
fn real_temp() -> PathBuf {
    let canonical = std::fs::canonicalize(std::env::temp_dir()).unwrap();
    PathBuf::from(canonical.to_string_lossy().trim_start_matches(r"\\?\"))
}

#[test]
fn builtin_rules_load() {
    Rules::builtin().unwrap();
}

#[test]
fn old_temp_file_is_a_safe_temp_finding() {
    let rules = Rules::builtin().unwrap();
    let temp = real_temp();
    let idx = index(vec![file(temp.join("old.tmp"), 100, 30), file(temp.join("new.tmp"), 100, 1)]);

    let findings = rules.evaluate(&idx, now());

    assert_eq!(findings.len(), 1);
    assert!(findings[0].path.ends_with("old.tmp"));
    assert_eq!(findings[0].category, Category::Temp);
    assert_eq!(findings[0].confidence, Confidence::Safe);
    assert!(!findings[0].reason.is_empty());
}

#[test]
fn the_first_matching_rule_wins() {
    let rule = |name: &str, glob: &str| {
        format!(
            "[[rule]]\nname = '{name}'\ncategory = 'Temp'\nconfidence = 'Safe'\npath_glob = '{glob}'\nreason = 'x'\n"
        )
    };
    let text = [rule("narrow", r"C:\Data\*.log"), rule("wide", r"C:\Data\*"), rule("late", "**/*.log")].concat();
    let rules = Rules::from_toml(&text).unwrap();
    let idx = index(vec![file(r"C:\Data\a.log", 1, 1), file(r"C:\Data\b.txt", 1, 1), file(r"C:\Other\c.LOG", 1, 1)]);

    let names: Vec<String> = rules.evaluate(&idx, now()).into_iter().map(|f| f.rule).collect();

    assert_eq!(names, ["narrow", "wide", "late"]);
}

#[test]
fn inactive_node_modules_is_one_review_finding() {
    let rules = Rules::builtin().unwrap();
    let idx = index(vec![
        file(r"C:\Dev\proj\src\main.js", 5, 200),
        file(r"C:\Dev\proj\node_modules\a\index.js", 100, 200),
        file(r"C:\Dev\proj\node_modules\a\node_modules\b\x.js", 50, 200),
    ]);

    let findings = rules.evaluate(&idx, now());

    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].path, PathBuf::from(r"C:\Dev\proj\node_modules"));
    assert_eq!(findings[0].size, 150);
    assert_eq!(findings[0].category, Category::DevArtifact);
    assert_eq!(findings[0].confidence, Confidence::Review);
}

#[test]
fn scan_starting_at_or_inside_node_modules_offers_no_folder() {
    let rules = Rules::builtin().unwrap();
    let package = PathBuf::from(r"C:\Dev\proj\node_modules\a");
    for root in [package.parent().unwrap(), package.as_path()] {
        let mut builder = IndexBuilder::new(root);
        builder.file(&package.join("index.js"), 100, days_ago(200));
        builder.file(&package.join(r"node_modules\b\x.js"), 50, days_ago(200));

        assert!(rules.evaluate(&builder.finish(), now()).is_empty(), "{}", root.display());
    }
}

#[test]
fn a_virtual_environment_is_offered_but_dependencies_inside_dot_folders_are_not() {
    let rules = Rules::builtin().unwrap();
    let idx = index(vec![
        file(r"C:\Users\a\.vscode\extensions\x\node_modules\y\index.js", 100, 200),
        file(r"C:\Dev\proj\.venv\Lib\site.py", 70, 200),
    ]);

    let findings = rules.evaluate(&idx, now());

    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].path, PathBuf::from(r"C:\Dev\proj\.venv"));

    // Choosing the dot folder itself, or a folder below it, changes nothing.
    for root in [r"C:\Users\a\.vscode", r"C:\Users\a\.vscode\extensions"] {
        let mut builder = IndexBuilder::new(root);
        let script = PathBuf::from(r"C:\Users\a\.vscode\extensions\x\node_modules\y\index.js");
        builder.file(&script, 100, days_ago(200));
        assert!(rules.evaluate(&builder.finish(), now()).is_empty(), "{root}");
    }
}

#[test]
fn active_project_keeps_its_node_modules() {
    let rules = Rules::builtin().unwrap();
    let idx = index(vec![
        file(r"C:\Dev\proj\src\main.js", 5, 2),
        file(r"C:\Dev\proj\node_modules\a\index.js", 100, 200),
    ]);

    assert!(rules.evaluate(&idx, now()).is_empty());
}

#[test]
fn protected_path_never_becomes_a_finding() {
    let rules = Rules::from_toml(
        r#"
        [[rule]]
        name = "Everything in Windows"
        category = "Temp"
        confidence = "Safe"
        path_glob = "C:\\Windows\\*"
        reason = "test"
        "#,
    )
    .unwrap();
    let idx = index(vec![file(r"C:\Windows\System32\x.dll", 1, 999)]);

    assert!(rules.evaluate(&idx, now()).is_empty());
}

#[test]
fn allowlisted_electron_cache_matches_but_user_data_does_not() {
    let rules = Rules::builtin().unwrap();
    let roaming = env("APPDATA");
    let idx = index(vec![
        file(roaming.join(r"Code\Code Cache\js\a"), 10, 30),
        file(roaming.join(r"code\gpucache\b"), 10, 30),
        file(roaming.join(r"Code\User\settings.json"), 10, 30),
        file(roaming.join(r"Discord\Local Storage\leveldb\c"), 10, 30),
    ]);

    let findings = rules.evaluate(&idx, now());

    assert_eq!(findings.len(), 2);
    assert!(findings.iter().all(|f| f.category == Category::AppCache && f.confidence == Confidence::Safe));
}

#[test]
fn invalid_rules_give_clear_errors() {
    let err = |text: &str| format!("{:#}", Rules::from_toml(text).err().expect("should fail"));

    assert!(err("this is not toml").contains("invalid rules file"));
    let rule = |glob: &str| {
        format!(
            "[[rule]]\nname = \"R\"\ncategory = \"Temp\"\nconfidence = \"Safe\"\npath_glob = '{glob}'\nreason = \"x\"\n"
        )
    };
    let msg = format!("{:#}", Rules::from_toml(&rule(r"%NO_SUCH_VAR_DEOX%\*")).err().unwrap());
    assert!(msg.contains("NO_SUCH_VAR_DEOX") && msg.contains("rule 'R'"), "{msg}");
    assert!(err(&rule(r"%TEMP\*")).contains("unterminated"));
    assert!(format!("{:#}", Rules::from_toml(&rule("[")).err().unwrap()).contains("rule 'R'"));
}

#[test]
fn forgotten_large_files_in_the_profile_are_offered_for_review() {
    const BIG: u64 = 100 << 20;
    let rules = Rules::builtin().unwrap();
    let home = env("USERPROFILE");
    let found = [r"Downloads\old.iso", r"Downloads\setup.exe", r"Backups\2024\photos.ZIP", r"VirtualBox VMs\win\disk.vhdx"];
    let left = [
        // Data of applications and tools.
        r"AppData\Local\Docker\wsl\data.vhdx",
        r"AppData\Local\Packages\distro\LocalState\ext4.vhdx",
        r".android\avd\phone\sdcard.iso",
        r"project\node_modules\pkg\binaries.zip",
        // Programs that may be in use where they are.
        r"Tools\portable.exe",
        r"Downloads\SomeGame\game.exe",
        // Protected, and a type no rule names.
        r"Documents\old.iso",
        r"Videos\holiday.zip",
        r"Downloads\film.mkv",
    ];
    let mut files: Vec<File> = found.iter().chain(&left).map(|p| file(home.join(p), BIG, 200)).collect();
    // Just too small, and just too recent.
    files.push(file(home.join(r"Downloads\small.iso"), BIG - 1, 200));
    files.push(file(home.join(r"Downloads\recent.iso"), BIG, 179));
    // Another drive is not the user's profile.
    let mut builder = IndexBuilder::new(r"C:\");
    for (path, size, age) in files {
        builder.file(&path, size, days_ago(age));
    }
    builder.file(&PathBuf::from(r"C:\Elsewhere\old.iso"), BIG, days_ago(200));

    let findings = rules.evaluate(&builder.finish(), now());

    let large: Vec<_> = findings.iter().filter(|f| f.category == Category::OldLarge).collect();
    let mut offered: Vec<_> = large.iter().map(|f| f.path.clone()).collect();
    offered.sort();
    let mut expected: Vec<_> = found.iter().map(|p| home.join(p)).collect();
    expected.sort();
    assert_eq!(offered, expected);
    assert!(large.iter().all(|f| f.confidence == Confidence::Review && f.modified.is_some()));
}

#[test]
fn only_the_cache_folders_of_browser_profiles_are_offered() {
    let rules = Rules::builtin().unwrap();
    let local = env("LOCALAPPDATA");
    let caches = [
        r"Google\Chrome\User Data\Default\Cache\Cache_Data\f_1",
        r"Google\Chrome\User Data\Profile 1\Code Cache\js\a",
        r"Microsoft\Edge\User Data\Profile 12\GPUCache\data_0",
        r"BraveSoftware\Brave-Browser\User Data\Profile 100\Cache\f_1",
        r"Vivaldi\User Data\Default\Cache\f_1",
        r"Opera Software\Opera Stable\Cache\f_1",
        r"Opera Software\Opera GX Stable\Default\Code Cache\js\a",
        r"Mozilla\Firefox\Profiles\ab12cd34.default-release\cache2\entries\A1",
        r"Mozilla\Firefox\Profiles\ab12cd34.default-release\startupCache\x.bin",
    ];
    let kept = [
        r"Google\Chrome\User Data\Default\Login Data",
        r"Google\Chrome\User Data\Default\Bookmarks",
        r"Google\Chrome\User Data\Profile 1\History",
        r"Google\Chrome\User Data\Default\Service Worker\CacheStorage\a\b",
        // A folder named like a cache, deeper inside a profile, belongs to whatever put it there.
        r"Google\Chrome\User Data\Profile 1\Extensions\abc\1.0\Cache\rules.bin",
        r"Microsoft\Edge\User Data\Profile 2\IndexedDB\site\Cache\blob",
        r"Google\Chrome\User Data\Profile 1000\Cache\f_1",
        r"Google\Chrome\User Data\Profile Backup\Cache\f_1",
        r"Opera Software\Opera Stable\Local Storage\leveldb\a",
        r"Mozilla\Firefox\Profiles\ab12cd34.default-release\storage\default\site\ls\data.sqlite",
    ];
    let files = caches.iter().chain(&kept).map(|p| file(local.join(p), 10, 1)).collect();
    let findings = rules.evaluate(&index(files), now());

    let mut offered: Vec<_> = findings.iter().map(|f| f.path.clone()).collect();
    offered.sort();
    let mut expected: Vec<_> = caches.iter().map(|p| local.join(p)).collect();
    expected.sort();
    assert_eq!(offered, expected);
    assert!(findings.iter().all(|f| f.category == Category::AppCache && f.confidence == Confidence::Safe));

    // The Firefox profile that holds passwords and bookmarks is never touched.
    let roaming = index(vec![file(env("APPDATA").join(r"Mozilla\Firefox\Profiles\x\cache2\a"), 10, 1)]);
    assert!(rules.evaluate(&roaming, now()).is_empty());
}

#[test]
fn explorer_caches_and_old_error_reports_are_offered() {
    let rules = Rules::builtin().unwrap();
    let windows = env("LOCALAPPDATA").join(r"Microsoft\Windows");
    let idx = index(vec![
        // Names Windows does not use, so the real files, which may be open, are not asked about.
        file(windows.join(r"Explorer\thumbcache_deox_test.db"), 10, 0),
        file(windows.join(r"Explorer\iconcache_deox_test.db"), 10, 0),
        file(windows.join(r"Explorer\ExplorerStartupLog.etl"), 10, 100),
        file(windows.join(r"WER\ReportArchive\AppCrash_x\Report.wer"), 10, 8),
        file(windows.join(r"WER\ReportQueue\AppCrash_y\memory.dmp"), 10, 30),
        file(windows.join(r"WER\ReportQueue\AppCrash_z\Report.wer"), 10, 2),
        file(windows.join(r"WER\settings.dat"), 10, 100),
    ]);

    let mut offered: Vec<String> = rules
        .evaluate(&idx, now())
        .iter()
        .map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    offered.sort();

    assert_eq!(offered, ["Report.wer", "iconcache_deox_test.db", "memory.dmp", "thumbcache_deox_test.db"]);
}

#[test]
fn a_rule_can_leave_out_files_that_are_open() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = PathBuf::from(
        std::fs::canonicalize(dir.path()).unwrap().to_string_lossy().trim_start_matches(r"\\?\"),
    );
    let (held, free) = (root.join("held.db"), root.join("free.db"));
    std::fs::write(&held, b"x").unwrap();
    std::fs::write(&free, b"x").unwrap();
    let rules = Rules::from_toml(
        "[[rule]]\nname = \"R\"\ncategory = \"AppCache\"\nconfidence = \"Safe\"\npath_glob = \"**/*.db\"\n\
         skip_in_use = true\nreason = \"x\"\n",
    )
    .unwrap();
    let mut builder = IndexBuilder::new(&root);
    for path in [&held, &free] {
        builder.file(path, 1, days_ago(1));
    }
    let idx = builder.finish();
    let offered = || rules.evaluate(&idx, now()).into_iter().map(|f| f.path).collect::<Vec<_>>();
    let other_program = std::fs::File::options().read(true).share_mode(0).open(&held).unwrap();

    assert_eq!(offered(), std::slice::from_ref(&free));

    drop(other_program);
    assert_eq!(offered(), [held.clone(), free.clone()]);
}

/// Paths of the developer folders offered for files that have not changed in 200 days.
fn offered_folders(root: &str, files: &[&str]) -> Vec<String> {
    let mut builder = IndexBuilder::new(root);
    for path in files {
        builder.file(&PathBuf::from(path), 10, days_ago(200));
    }
    let findings = Rules::builtin().unwrap().evaluate(&builder.finish(), now());
    let mut offered: Vec<String> = findings
        .into_iter()
        .filter(|f| f.category == Category::DevArtifact)
        .map(|f| f.path.display().to_string())
        .collect();
    offered.sort();
    offered
}

#[test]
fn build_output_is_offered_only_beside_its_project_file() {
    let offered = offered_folders(
        r"C:\",
        &[
            r"C:\Dev\rust\Cargo.toml",
            r"C:\Dev\rust\target\debug\app.exe",
            r"C:\Dev\java\pom.xml",
            r"C:\Dev\java\target\app.jar",
            r"C:\Dev\net\App.csproj",
            r"C:\Dev\net\bin\App.dll",
            r"C:\Dev\net\obj\cache.bin",
            r"C:\Dev\py\main.py",
            r"C:\Dev\py\pkg\__pycache__\a.pyc",
            r"C:\Dev\py\.pytest_cache\v\lastfailed",
            // The same names without a project file beside them are ordinary folders.
            r"C:\Photos\target\a.jpg",
            r"C:\Tools\bin\tool.exe",
            r"C:\Tools\obj\data",
            // A project file elsewhere does not count.
            r"C:\Dev\net\docs\bin\manual.pdf",
        ],
    );

    assert_eq!(
        offered,
        [
            r"C:\Dev\java\target",
            r"C:\Dev\net\bin",
            r"C:\Dev\net\obj",
            r"C:\Dev\py\.pytest_cache",
            r"C:\Dev\py\pkg\__pycache__",
            r"C:\Dev\rust\target",
        ]
    );
}

#[test]
fn what_applications_ship_under_app_data_is_not_offered() {
    let offered = offered_folders(
        r"C:\",
        &[
            r"C:\Users\a\AppData\Local\Discord\app-1\modules\voice\node_modules\x\index.js",
            r"C:\Users\a\AppData\Local\Programs\Python\Lib\__pycache__\os.pyc",
            r"C:\Users\a\AppData\Local\Tool\.venv\pyvenv.cfg",
        ],
    );

    assert!(offered.is_empty(), "{offered:?}");
}

#[test]
fn a_folder_that_only_shares_a_name_with_build_output_does_not_hide_what_is_inside() {
    // `bin` has no project file beside it, so the dependencies inside are judged on their own.
    let files = [r"C:\Users\a\bin\site\node_modules\x\index.js"];

    assert_eq!(offered_folders(r"C:\", &files), [r"C:\Users\a\bin\site\node_modules"]);
    // A scan started below such a folder is not mistaken for one started inside an artifact.
    assert_eq!(offered_folders(r"C:\Users\a\bin", &files), [r"C:\Users\a\bin\site\node_modules"]);
}

#[test]
fn a_scan_started_inside_real_build_output_offers_nothing() {
    // The default temporary folder name starts with a dot, which would hide the nested folder anyway.
    let dir = tempfile::Builder::new().prefix("deox-").tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap().to_string_lossy().trim_start_matches(r"\\?\").to_string();
    let output = format!(r"{root}\target\debug");
    let nested = format!(r"{output}\gen\node_modules\x.js");
    // Under the temporary folder, which is under AppData, the built-in rules offer no folder.
    let rules = Rules::from_toml(
        "[[rule]]\nname = \"out\"\ncategory = \"DevArtifact\"\nconfidence = \"Review\"\nkind = \"dir\"\n\
         path_glob = \"**/target\"\nbeside_glob = \"Cargo.toml\"\nreason = \"x\"\n\
         [[rule]]\nname = \"modules\"\ncategory = \"DevArtifact\"\nconfidence = \"Review\"\nkind = \"dir\"\n\
         path_glob = \"**/node_modules\"\nreason = \"x\"\n",
    )
    .unwrap();
    let offered = || {
        let mut builder = IndexBuilder::new(&output);
        builder.file(&PathBuf::from(&nested), 10, days_ago(200));
        rules.evaluate(&builder.finish(), now()).len()
    };
    assert_eq!(offered(), 1, "without a project file, `target` is an ordinary folder");

    std::fs::write(format!(r"{root}\Cargo.toml"), b"").unwrap();

    assert_eq!(offered(), 0);
}

#[test]
fn a_file_rule_cannot_ask_for_a_neighbour() {
    let text = "[[rule]]\nname = \"R\"\ncategory = \"Temp\"\nconfidence = \"Safe\"\npath_glob = '*'\n\
                beside_glob = 'x'\nreason = \"x\"\n";

    let message = format!("{:#}", Rules::from_toml(text).err().expect("should fail"));

    assert!(message.contains("beside_glob") && message.contains("rule 'R'"), "{message}");
}

fn rule_text(name: &str, glob: &str, more: &str) -> String {
    format!(
        "[[rule]]\nname = '{name}'\ncategory = 'Temp'\nconfidence = 'Safe'\npath_glob = '{glob}'\n{more}reason = 'mine'\n"
    )
}

#[test]
fn the_users_own_rules_add_suggestions_that_are_never_preselected() {
    let folder = tempfile::tempdir().unwrap();
    let write = |name: &str, text: String| std::fs::write(folder.path().join(name), text).unwrap();
    write("a.toml", rule_text("junk", "**/*.junk", "") + &rule_text("temporary", r"%TEMP%\*", ""));
    write("b.TOML", rule_text("scratch", "**/scratch", "kind = 'dir'\n"));
    write("c-broken.toml", "this is not toml".into());
    // One mistake leaves the whole file out, including its sound rules.
    write("d-typo.toml", rule_text("fine", "**/*.fine", "") + &rule_text("typo", "**/*.x", "min_age = 3\n"));
    write("notes.txt", "not a rule file".into());

    let (own, problems) = Rules::from_user_folder(folder.path());

    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(problems[0].contains("c-broken.toml"));
    assert!(problems[1].contains("d-typo.toml") && problems[1].contains("min_age"));

    let temp = real_temp().join("old.tmp");
    let idx = index(vec![
        file(r"C:\Data\a.junk", 1, 1),
        file(r"C:\Data\a.fine", 1, 1),
        file(r"C:\Data\scratch\x", 1, 1),
        file(r"C:\Windows\System32\a.junk", 1, 1),
        file(temp.clone(), 1, 30),
    ]);
    let mut findings = Rules::builtin().unwrap().evaluate(&idx, now());
    own.add_to(&mut findings, &idx, now());

    let mut listed: Vec<_> = findings.iter().map(|f| (f.path.clone(), f.rule.as_str(), f.confidence)).collect();
    listed.sort_by(|a, b| a.0.cmp(&b.0));
    let mut expected = vec![
        (PathBuf::from(r"C:\Data\a.junk"), "junk", Confidence::Review),
        (PathBuf::from(r"C:\Data\scratch"), "scratch", Confidence::Review),
        // Listed once, as the built-in rule judges it.
        (temp, "User temporary files", Confidence::Safe),
    ];
    expected.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(listed, expected);
    let junk = findings.iter().find(|f| f.rule == "junk").unwrap();
    assert_eq!(junk.reason, "Your rule \"junk\": mine");
}

#[test]
fn no_rules_folder_is_normal_and_an_unreadable_one_is_reported() {
    let folder = tempfile::tempdir().unwrap();

    assert!(Rules::from_user_folder(&folder.path().join("rules")).1.is_empty());

    let file = folder.path().join("rules");
    std::fs::write(&file, b"a file where the folder should be").unwrap();
    assert_eq!(Rules::from_user_folder(&file).1.len(), 1);
}

#[test]
fn the_example_in_the_readme_is_a_valid_rule() {
    let readme = include_str!("../../README.md");
    let example = readme.split("```toml").nth(1).unwrap().split("```").next().unwrap();

    Rules::from_toml(example).unwrap();
}
