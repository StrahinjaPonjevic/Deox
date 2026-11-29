//! The text files with one entry per line that hold the user's choices.

use std::fs;
use std::io;
use std::path::Path;

/// The entries in `file`, without blank lines; none if there is no such file yet. A file that
/// cannot be read is an error, so that it is never mistaken for an empty one and overwritten.
pub(crate) fn read(file: &Path) -> io::Result<Vec<String>> {
    match fs::read_to_string(file) {
        Ok(text) => Ok(text.lines().filter(|line| !line.trim().is_empty()).map(String::from).collect()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

/// Writes the entries beside `file` first and then replaces it, so a failure leaves the old one.
pub(crate) fn write(file: &Path, entries: impl Iterator<Item = String>) -> io::Result<()> {
    let text: String = entries.map(|entry| entry + "\n").collect();
    let fresh = file.with_extension("tmp");
    file.parent().map_or(Ok(()), fs::create_dir_all)?;
    fs::write(&fresh, text)?;
    fs::rename(&fresh, file)
}
