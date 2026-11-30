//! Only `the_real_bin_can_be_looked_into` touches the Recycle Bin of this computer, and it only
//! reads. Everything else stands in for it: what is emptied cannot be brought back.

use anyhow::anyhow;
use deox_core::delete::{read_log, Outcome};
use deox_core::recycle::{empty_bin, Bin, BinContents};
use std::fs;
use std::path::PathBuf;

const FOUND: BinContents = BinContents { items: 3, bytes: 500 };

fn log_in(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join("logs/actions.log")
}

#[test]
fn emptying_returns_what_was_there_and_records_it_once() {
    let dir = tempfile::tempdir().unwrap();
    let bin = Bin { contents: || Ok(FOUND), empty: || Ok(()) };

    assert_eq!(empty_bin(bin, &log_in(&dir)).unwrap(), FOUND);

    let read = read_log(&log_in(&dir)).unwrap();
    let entries: Vec<_> = read.entries.into_iter().map(|e| (e.outcome, e.size, e.path)).collect();
    assert_eq!(entries, [(Some(Outcome::Emptied), 500, PathBuf::from("Recycle Bin (3 items)"))]);
    // Announced before it is done, so that a crash on the way leaves a trace.
    let text = fs::read_to_string(log_in(&dir)).unwrap();
    assert!(text.lines().next().unwrap().contains("\tPENDING\t500\t"), "{text}");
}

#[test]
fn a_refusal_is_reported_and_recorded() {
    let dir = tempfile::tempdir().unwrap();
    let bin = Bin { contents: || Ok(FOUND), empty: || Err(anyhow!("access denied")) };

    assert!(empty_bin(bin, &log_in(&dir)).is_err());

    let read = read_log(&log_in(&dir)).unwrap();
    assert_eq!(read.entries.len(), 1);
    assert_eq!(read.entries[0].outcome, Some(Outcome::Failed("access denied".into())));
}

#[test]
fn an_empty_bin_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let bin = Bin { contents: || Ok(BinContents::default()), empty: || panic!("there is nothing to empty") };

    assert_eq!(empty_bin(bin, &log_in(&dir)).unwrap().items, 0);
    assert!(!log_in(&dir).exists());
}

#[test]
fn nothing_is_emptied_if_the_log_cannot_be_written() {
    let dir = tempfile::tempdir().unwrap();
    let blocker = dir.path().join("blocker");
    fs::write(&blocker, b"a file, not a folder").unwrap();
    let bin = Bin { contents: || Ok(FOUND), empty: || panic!("emptied without a record") };

    assert!(empty_bin(bin, &blocker.join("actions.log")).is_err());
}

#[test]
fn the_real_bin_can_be_looked_into() {
    let started = std::time::Instant::now();
    let found = (Bin::SYSTEM.contents)().unwrap();
    println!("{found:?} in {:?}", started.elapsed());
}
