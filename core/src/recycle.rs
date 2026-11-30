//! Looks into the Recycle Bin and empties it. This is the one thing Deox does that cannot be
//! undone, so the user confirms it first and the action log records it.

use crate::delete::{log_line, open_log, Outcome};
use anyhow::{bail, Result};
use std::ffi::c_void;
use std::path::Path;
use std::ptr;

/// What is in the current user's Recycle Bin, all drives together.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BinContents {
    pub items: u64,
    pub bytes: u64,
}

/// The calls that look into the Recycle Bin and empty it, handed around as a value so that tests
/// can stand in for the real one, whose contents cannot be brought back.
#[derive(Clone, Copy)]
pub struct Bin {
    pub contents: fn() -> Result<BinContents>,
    pub empty: fn() -> Result<()>,
}

impl Bin {
    /// The Recycle Bin of Windows.
    pub const SYSTEM: Bin = Bin { contents: system_contents, empty: system_empty };
}

/// Deletes everything in the Recycle Bin for good, records it in `log` and returns what was there.
/// The caller must have the user's confirmation. If the log cannot be written, nothing is deleted.
pub fn empty_bin(bin: Bin, log: &Path) -> Result<BinContents> {
    let found = (bin.contents)()?;
    // Windows reports an error for emptying a bin with nothing in it.
    if found.items == 0 {
        return Ok(found);
    }
    let mut file = open_log(log)?;
    let items = if found.items == 1 { "1 item".into() } else { format!("{} items", found.items) };
    let what = format!("Recycle Bin ({items})");
    log_line(&mut file, "PENDING", found.bytes, Path::new(&what))?;
    let emptied = (bin.empty)();
    let outcome = match &emptied {
        Ok(()) => Outcome::Emptied,
        Err(e) => Outcome::Failed(format!("{e:#}")),
    };
    log_line(&mut file, &outcome.label(), found.bytes, Path::new(&what))?;
    emptied.map(|()| found)
}

#[repr(C)]
// The 32-bit headers pack this structure.
#[cfg_attr(target_arch = "x86", repr(packed))]
struct QueryInfo {
    size: u32,
    bytes: i64,
    items: i64,
}

const SHERB_NOCONFIRMATION: u32 = 0x1;
const SHERB_NOPROGRESSUI: u32 = 0x2;
const SHERB_NOSOUND: u32 = 0x4;
const COINIT_APARTMENTTHREADED: u32 = 0x2;

#[link(name = "shell32")]
extern "system" {
    fn SHQueryRecycleBinW(root: *const u16, info: *mut QueryInfo) -> i32;
    fn SHEmptyRecycleBinW(window: *mut c_void, root: *const u16, flags: u32) -> i32;
}

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, model: u32) -> i32;
    fn CoUninitialize();
}

fn system_contents() -> Result<BinContents> {
    let mut info = QueryInfo { size: std::mem::size_of::<QueryInfo>() as u32, bytes: 0, items: 0 };
    // SAFETY: no root means every drive; `info` is live and states its own size.
    let result = unsafe { SHQueryRecycleBinW(ptr::null(), &mut info) };
    if result < 0 {
        bail!("Windows could not look into the Recycle Bin (error {result:#010x})");
    }
    Ok(BinContents { items: info.items.max(0) as u64, bytes: info.bytes.max(0) as u64 })
}

fn system_empty() -> Result<()> {
    // The shell expects COM on the thread that asks it to delete.
    // SAFETY: the reserved pointer must be null.
    let com = unsafe { CoInitializeEx(ptr::null_mut(), COINIT_APARTMENTTHREADED) };
    // The window asks for confirmation itself, so Windows shows nothing of its own.
    let flags = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
    // SAFETY: both pointers may be null: no owner window, and every drive.
    let result = unsafe { SHEmptyRecycleBinW(ptr::null_mut(), ptr::null(), flags) };
    if com >= 0 {
        // SAFETY: balances the successful initialization above, on the same thread.
        unsafe { CoUninitialize() };
    }
    if result < 0 {
        bail!("Windows could not empty the Recycle Bin (error {result:#010x})");
    }
    Ok(())
}
