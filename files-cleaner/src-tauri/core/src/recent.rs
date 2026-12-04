use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::scanner::millis;
use crate::settings;

const KEEP: usize = 3;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentScanRoot {
    pub path: PathBuf,
    /// When its scan last started, in milliseconds since the Unix epoch.
    pub last_scanned: i64,
    /// False once the folder is deleted, renamed or on an unplugged drive.
    pub exists: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stored {
    path: PathBuf,
    last_scanned: i64,
}

const SECTION: &str = "recentScanRoots";

pub fn record_recent_scan_root(settings: &Path, scan_root: &Path) -> io::Result<()> {
    settings::update_section(settings, SECTION, |entries: Option<Vec<Stored>>| {
        let mut entries = entries.unwrap_or_default();
        entries.retain(|entry| entry.path != scan_root);
        entries.insert(
            0,
            Stored {
                path: scan_root.to_path_buf(),
                last_scanned: millis(SystemTime::now()),
            },
        );
        entries.truncate(KEEP);
        Some(entries)
    })
}

/// A broken list reads as empty, so it never stands in the way of Home.
pub fn recent_scan_roots(settings: &Path) -> Vec<RecentScanRoot> {
    settings::read_section::<Vec<Stored>>(settings, SECTION)
        .unwrap_or_default()
        .into_iter()
        .map(|entry| RecentScanRoot {
            exists: entry.path.is_dir(),
            path: entry.path,
            last_scanned: entry.last_scanned,
        })
        .collect()
}

pub fn remove_recent_scan_root(settings: &Path, scan_root: &Path) -> io::Result<()> {
    if !recent_scan_roots(settings)
        .iter()
        .any(|entry| entry.path == scan_root)
    {
        return Ok(());
    }
    settings::update_section(settings, SECTION, |entries: Option<Vec<Stored>>| {
        let mut entries = entries.unwrap_or_default();
        entries.retain(|entry| entry.path != scan_root);
        Some(entries)
    })
}
