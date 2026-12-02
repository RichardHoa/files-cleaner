use std::io;
use std::path::Path;

use crate::journal::{
    lock_sessions, remove_all_sessions, remove_if_there, remove_scan_root_locks, SessionError,
};

/// What the app keeps about the user's files, as opposed to their settings.
/// The card store isn't here, as the core doesn't know it.
pub struct FileRecords<'a> {
    pub journal_dir: &'a Path,
    pub recent_scan_roots: &'a Path,
    pub reading_pace: &'a Path,
}

/// Refused while a Session runs, as its Journal would go with the rest. Past
/// Sessions can't be undone afterwards.
pub fn forget_all_files(
    records: &FileRecords,
    clear_cards: impl FnOnce() -> io::Result<()>,
) -> Result<(), SessionError> {
    let _lock = lock_sessions(records.journal_dir)?;
    clear_cards()?;
    remove_all_sessions(records.journal_dir)?;
    remove_scan_root_locks(records.journal_dir)?;
    remove_if_there(records.recent_scan_roots)?;
    remove_if_there(records.reading_pace)?;
    Ok(())
}
