use std::io;
use std::path::Path;

use crate::journal::{lock_sessions, remove_all_sessions, remove_scan_root_locks, SessionError};
use crate::settings;

/// What the app keeps about the user's files, as opposed to their settings.
/// The card store isn't here, as the core doesn't know it.
pub struct FileRecords<'a> {
    pub journal_dir: &'a Path,
    /// Only its Recent Scan Roots and reading pace go.
    pub settings: &'a Path,
}

/// Refused while a Session runs, as its Journal would go with the rest. Past
/// Sessions can't be undone afterwards.
pub fn forget_all_files(
    records: &FileRecords,
    clear_cards: impl FnOnce() -> io::Result<()>,
) -> Result<(), SessionError> {
    let _lock = lock_sessions(records.journal_dir)?;
    // First, so a settings file that can't be saved stops it before anything
    // is gone.
    for section in ["recentScanRoots", "readingPace"] {
        settings::update_section(records.settings, section, |_: Option<serde_json::Value>| {
            None
        })?;
    }
    clear_cards()?;
    remove_all_sessions(records.journal_dir)?;
    remove_scan_root_locks(records.journal_dir)?;
    Ok(())
}
