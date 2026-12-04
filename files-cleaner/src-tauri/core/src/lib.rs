//! No UI and no Tauri (ADR-0003). The public functions here are the test seam.

mod atomic_file;
mod clash;
mod config;
mod database;
mod download_hosts;
mod duplicates;
mod executor;
mod folder_name;
mod forget;
mod journal;
mod model_link;
mod os_trash;
mod planner;
mod protection;
mod recent;
mod rules;
mod scanner;
mod session_id;
mod session_journal;
mod sessions;
mod settings;
mod suggested_folders;
mod volume;

pub use atomic_file::write_atomically;
pub use config::{
    load_config, read_config, reset_config, save_config, Config, ConfigError, DefaultCopyRule,
    GroupingSettings, SettingChange, EXAMPLE_CONFIG,
};
pub use database::{delete_database, is_damaged, open_database, Durability};
pub use download_hosts::{check_download, follow_redirect, Hop};
pub use duplicates::{
    duplicate_groups, DuplicateCopy, DuplicateGroup, DuplicatePhase, DuplicateProgress,
};
pub use executor::{
    redo_operations, redo_with_progress, retry_operations, retry_with_progress, run,
    run_with_progress, undo, undo_operations, undo_with_progress, NoteKind, Outcome, RunPhase,
    RunProgress, Summary,
};
pub use folder_name::safe_folder_name;
pub use forget::{forget_all_files, FileRecords};
pub use journal::{busy_scan_root, lock_scan_root, lock_sessions, SessionError, SessionLock};
pub use model_link::{describing_model_link, ModelLink};
pub use os_trash::{OsTrash, SystemTrash};
pub use planner::{
    build_emptied_folders_plan, build_plan, build_plan_with_progress, Operation, OperationKind,
    Plan, Reason, SourceState,
};
pub use recent::{
    recent_scan_roots, record_recent_scan_root, remove_recent_scan_root, RecentScanRoot,
};
pub use rules::{
    rule_problem, DateField, DateGrouping, DateMatch, GroupBy, MeaningFolder, NameHow, NameMatch,
    Rule, RuleMatch,
};
pub use scanner::{
    scan, scan_root_warning, scan_with_progress, ScanEntry, ScanError, ScanProgress, ScanResult,
};
pub use session_journal::OperationState;
pub use sessions::{
    delete_all_sessions, list_sessions, session_details, KeptCopy, SessionDetails, SessionInfo,
    SessionOperation, SessionPage, SessionStatus,
};
pub use settings::{move_old_settings, read_section, save_section};
pub use suggested_folders::{
    build_review_plan, build_suggested_folders_plan, DuplicateChoice, FileChoice, FolderChoice,
    SuggestedFolderChoice, SuggestedFolderError,
};
pub use volume::different_disks;
