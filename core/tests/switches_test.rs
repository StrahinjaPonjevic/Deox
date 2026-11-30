use deox_core::report::{Category, Confidence, Finding};
use deox_core::rules::Rules;
use deox_core::switches::SwitchedOff;

fn finding(path: &str, rule: &str) -> Finding {
    Finding {
        path: path.into(),
        size: 1,
        modified: None,
        category: Category::Temp,
        confidence: Confidence::Safe,
        rule: rule.into(),
        reason: "r".into(),
        uninstall: None,
        kept: None,
    }
}

#[test]
fn switched_off_rules_are_remembered_and_can_come_back() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("data").join("switched-off-rules.txt");
    let mut off = SwitchedOff::load(&file).unwrap();
    off.set("Browser cache", true).unwrap();
    off.set("Crash dumps", true).unwrap();
    off.save(&file).unwrap();

    let mut off = SwitchedOff::load(&file).unwrap();
    assert!(off.contains("Browser cache") && off.contains("Crash dumps"));
    assert!(!off.contains("User temporary files"));

    off.set("Browser cache", false).unwrap();
    off.save(&file).unwrap();
    assert!(!SwitchedOff::load(&file).unwrap().contains("Browser cache"));
    assert!(off.set("two\nrules", true).is_err());
    assert!(SwitchedOff::load(dir.path()).is_err(), "a list that cannot be read is not an empty one");
}

#[test]
fn findings_of_switched_off_rules_are_set_aside() {
    let mut off = SwitchedOff::default();
    off.set("b", true).unwrap();
    let mut findings = vec![finding(r"C:\1", "a"), finding(r"C:\2", "b"), finding(r"C:\3", "a")];

    let aside = off.take_from(&mut findings);

    assert_eq!(findings.iter().map(|f| f.rule.as_str()).collect::<Vec<_>>(), ["a", "a"]);
    assert_eq!(aside.iter().map(|f| f.rule.as_str()).collect::<Vec<_>>(), ["b"]);
}

#[test]
fn every_built_in_rule_has_a_name_of_its_own() {
    // Rules are switched off by name.
    let rules = Rules::builtin().unwrap();
    let mut names: Vec<&str> = rules.list().map(|(name, _, _)| name).collect();
    let count = names.len();
    names.sort_unstable();
    names.dedup();

    assert!(count > 10);
    assert_eq!(names.len(), count);
}
