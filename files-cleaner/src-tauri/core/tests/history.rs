mod common;

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use common::{
    build_plan, build_suggested_folders_plan, empty_config, folder_plan, journal_database,
    journal_dir, real_path, run, scan_root, undo, write,
};
use files_cleaner_core::{
    busy_scan_root, list_sessions, lock_scan_root, lock_sessions, scan, session_details,
    FileChoice, FolderChoice, KeptCopy, Plan, Reason, SessionError, SuggestedFolderChoice,
};
use tempfile::TempDir;

fn all_ids(plan: &Plan) -> Vec<String> {
    plan.operations.iter().map(|op| op.id.clone()).collect()
}

fn session_count(journal: &Path) -> usize {
    list_sessions(journal, 0, usize::MAX).unwrap().total
}

#[test]
fn locking_every_session_is_busy_while_one_scan_root_is_locked() {
    let dir = scan_root();
    let journal = journal_dir();
    let _held = lock_scan_root(journal.path(), dir.path()).unwrap();

    let locked = lock_sessions(journal.path());

    assert!(matches!(locked, Err(SessionError::Busy)));
}

#[test]
fn a_scan_root_cant_be_locked_while_every_session_is_locked() {
    let dir = scan_root();
    let journal = journal_dir();
    let _every = lock_sessions(journal.path()).unwrap();

    let locked = lock_scan_root(journal.path(), dir.path());

    assert!(matches!(locked, Err(SessionError::Busy)));
}

#[test]
fn busy_scan_root_finds_a_locked_folder_above_a_path_and_none_when_free() {
    let dir = scan_root();
    let journal = journal_dir();
    let root = real_path(dir.path());
    let inside = root.join("a/b/file.txt");
    assert_eq!(busy_scan_root(journal.path(), &inside).unwrap(), None);

    let held = lock_scan_root(journal.path(), &root).unwrap();
    assert_eq!(busy_scan_root(journal.path(), &inside).unwrap(), Some(root));

    drop(held);
    assert_eq!(busy_scan_root(journal.path(), &inside).unwrap(), None);
}

#[test]
#[cfg(windows)]
fn busy_scan_root_sees_a_lock_whether_the_path_has_the_long_form_or_not() {
    let dir = scan_root();
    let journal = journal_dir();
    let long = fs::canonicalize(dir.path()).unwrap();
    assert!(long.to_string_lossy().starts_with(r"\\?\"), "{long:?}");
    let _held = lock_scan_root(journal.path(), &real_path(dir.path())).unwrap();

    let busy = busy_scan_root(journal.path(), &long.join("file.txt")).unwrap();

    assert_eq!(busy, Some(long));
}

#[test]
fn undoing_an_unknown_or_malformed_session_id_says_there_is_no_such_session() {
    let journal = journal_dir();
    for id in ["2020-01-01_00-00-00-000Z", "../journal", ""] {
        let undone = undo(id, journal.path());

        assert!(
            matches!(&undone, Err(SessionError::UnknownSession(said)) if said == id),
            "{id:?}: {undone:?}"
        );
    }
}

#[test]
fn an_old_journal_with_an_invalid_session_id_is_not_imported() {
    let journal = journal_dir();
    let lines = [
        serde_json::json!({ "id": "../escape", "scanRoot": "/root", "startedAt": 0 }),
        serde_json::json!({ "record": "finished" }),
    ];
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    let old = write(journal.path(), "escape.jsonl", &text);

    assert_eq!(session_count(journal.path()), 0);
    assert!(old.exists());
}

#[test]
#[cfg(unix)]
fn a_scan_root_that_isnt_unicode_is_refused_before_anything_is_written() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let dir = scan_root();
    let journal = journal_dir();
    write(dir.path(), "a.txt", "a");
    let mut plan = folder_plan(dir.path(), "Notes", FolderChoice::CreateHere, &["a.txt"]);
    plan.root = plan.root.join(OsStr::from_bytes(b"caf\xe9"));

    let ran = run(&plan, &all_ids(&plan), journal.path());

    assert!(
        matches!(&ran, Err(SessionError::Io(e)) if e.to_string().contains("isn't valid Unicode")),
        "{ran:?}"
    );
    assert!(dir.path().join("a.txt").exists());
    assert!(!dir.path().join("Notes").exists());
    assert_eq!(session_count(journal.path()), 0);
}

/// As `session_id` names a Session started at `millis`.
fn session_id_at(millis: u64) -> String {
    let (secs, ms) = (millis / 1000, millis % 1000);
    let (days, secs) = (secs / 86_400, secs % 86_400);
    let z = days as i64 + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let (hour, minute, second) = (secs / 3600, secs / 60 % 60, secs % 60);
    format!("{year:04}-{month:02}-{day:02}_{hour:02}-{minute:02}-{second:02}-{ms:03}Z")
}

/// Every millisecond of the next minute already has a Session, so the Run's
/// start is bound to share one, however long the test takes to get there.
#[test]
fn two_sessions_started_in_the_same_millisecond_get_different_ids() {
    let dir = scan_root();
    let journal = journal_dir();
    write(dir.path(), "a.txt", "a");
    let plan = folder_plan(dir.path(), "Notes", FolderChoice::CreateHere, &["a.txt"]);
    // Makes the Journal's tables.
    session_count(journal.path());
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let minute = Duration::from_secs(60);
    let first = now.as_millis() as u64;
    let taken: HashSet<String> = (first..first + minute.as_millis() as u64)
        .map(session_id_at)
        .collect();
    let mut db = journal_database(journal.path());
    let tx = db.transaction().unwrap();
    for id in &taken {
        tx.execute(
            "INSERT INTO sessions (id, scan_root, started_at) VALUES (?1, '/elsewhere', 0)",
            [id],
        )
        .unwrap();
    }
    tx.commit().unwrap();

    let id = run(&plan, &all_ids(&plan), journal.path())
        .unwrap()
        .session_id
        .unwrap();

    let (base, _) = id.rsplit_once('-').unwrap();
    assert!(!taken.contains(&id), "{id}");
    assert!(taken.contains(base), "{id}");
}

/// The Session that trashed one of two Duplicates, and the kept copy's path
/// relative to the Scan Root.
fn trash_a_duplicate(dir: &TempDir, journal: &Path) -> (String, String) {
    write(dir.path(), "keep.txt", "same contents");
    write(dir.path(), "a/copy.txt", "same contents");
    let config = empty_config(dir.path());
    let plan = build_plan(&scan(dir.path(), &config).unwrap(), &config);
    let (trashed, kept) = plan
        .operations
        .iter()
        .find_map(|op| match &op.reason {
            Reason::Duplicate { kept: Some(kept) } => Some((op, kept)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no Duplicate in {:?}", plan.operations));
    let kept = kept.join("/");
    let session = run(&plan, std::slice::from_ref(&trashed.id), journal)
        .unwrap()
        .session_id
        .unwrap();
    (session, kept)
}

fn file_into(dir: &TempDir, journal: &Path, folder: &str, file: &str) {
    let filing = folder_plan(dir.path(), folder, FolderChoice::CreateHere, &[file]);
    run(&filing, &all_ids(&filing), journal).unwrap();
}

fn kept_copy(session: &str, journal: &Path) -> Option<KeptCopy> {
    session_details(session, journal).unwrap().operations[0]
        .kept_copy
        .clone()
}

fn file_name(relative: &str) -> &str {
    relative.rsplit('/').next().unwrap()
}

#[test]
fn a_kept_copy_moved_by_a_later_session_is_followed_to_where_it_is_now() {
    let dir = scan_root();
    let journal = journal_dir();
    let (session, kept) = trash_a_duplicate(&dir, journal.path());
    let name = file_name(&kept);
    file_into(&dir, journal.path(), "Notes", &kept);
    file_into(&dir, journal.path(), "Archive", &format!("Notes/{name}"));

    assert_eq!(
        kept_copy(&session, journal.path()),
        Some(KeptCopy::At {
            path: real_path(dir.path()).join("Archive").join(name)
        })
    );
}

#[test]
fn a_kept_copy_later_trashed_is_shown_as_in_the_trash() {
    let dir = scan_root();
    let journal = journal_dir();
    let (session, kept) = trash_a_duplicate(&dir, journal.path());
    let scanned = scan(dir.path(), &empty_config(dir.path())).unwrap();
    let trashing = build_suggested_folders_plan(
        &scanned,
        &[SuggestedFolderChoice {
            under: Vec::new(),
            name: "Old".to_string(),
            choice: FolderChoice::CreateHere,
            files: vec![(real_path(&dir.path().join(&kept)), FileChoice::Trash)],
        }],
    )
    .unwrap();
    run(&trashing, &all_ids(&trashing), journal.path()).unwrap();

    assert_eq!(kept_copy(&session, journal.path()), Some(KeptCopy::InTrash));
}

#[test]
fn a_kept_copy_later_lost_is_unknown() {
    let dir = scan_root();
    let journal = journal_dir();
    let (session, kept) = trash_a_duplicate(&dir, journal.path());
    file_into(&dir, journal.path(), "Notes", &kept);
    fs::remove_file(dir.path().join("Notes").join(file_name(&kept))).unwrap();

    assert_eq!(kept_copy(&session, journal.path()), Some(KeptCopy::Unknown));
}

/// Only an old Journal can hold a done Trash with no landing recorded.
#[test]
fn a_kept_copy_trashed_where_its_landing_was_never_recorded_is_unknown() {
    let dir = scan_root();
    let journal = journal_dir();
    let (session, kept) = trash_a_duplicate(&dir, journal.path());
    let path = real_path(&dir.path().join(&kept));
    fs::remove_file(&path).unwrap();
    let id = "2999-01-01_00-00-00-000Z";
    let lines = [
        serde_json::json!({ "id": id, "scanRoot": real_path(dir.path()), "startedAt": 0 }),
        serde_json::json!({
            "record": "operation", "operationId": "op", "kind": "trash", "source": path,
            "planned": { "size": 13, "modified": 0, "isPackage": false },
        }),
        serde_json::json!({ "record": "outcome", "operationId": "op", "phase": "run", "outcome": "done", "reason": null }),
        serde_json::json!({ "record": "finished" }),
    ];
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    write(journal.path(), &format!("{id}.jsonl"), &text);

    assert_eq!(kept_copy(&session, journal.path()), Some(KeptCopy::Unknown));
}

#[test]
fn an_old_journal_that_isnt_text_is_left_where_it_is() {
    let journal = journal_dir();
    let old = journal.path().join("1999-01-01_00-00-00-000Z.jsonl");
    fs::write(&old, [0xff, 0xfe, 0x00]).unwrap();

    assert_eq!(session_count(journal.path()), 0);
    assert!(old.exists());
}

#[test]
fn every_kept_copy_moved_by_a_later_session_is_followed() {
    let dir = scan_root();
    let journal = journal_dir();
    write(dir.path(), "keep1.txt", "first contents");
    write(dir.path(), "a/copy1.txt", "first contents");
    write(dir.path(), "keep2.txt", "second contents");
    write(dir.path(), "b/copy2.txt", "second contents");
    let config = empty_config(dir.path());
    let plan = build_plan(&scan(dir.path(), &config).unwrap(), &config);
    let (trashed, kept): (Vec<String>, Vec<String>) = plan
        .operations
        .iter()
        .filter_map(|op| match &op.reason {
            Reason::Duplicate { kept: Some(kept) } => Some((op.id.clone(), kept.join("/"))),
            _ => None,
        })
        .unzip();
    assert_eq!(kept.len(), 2, "{:?}", plan.operations);
    let session = run(&plan, &trashed, journal.path())
        .unwrap()
        .session_id
        .unwrap();
    let kept: Vec<&str> = kept.iter().map(String::as_str).collect();
    let filing = folder_plan(dir.path(), "Notes", FolderChoice::CreateHere, &kept);
    run(&filing, &all_ids(&filing), journal.path()).unwrap();

    let followed: Vec<Option<KeptCopy>> = session_details(&session, journal.path())
        .unwrap()
        .operations
        .into_iter()
        .map(|op| op.kept_copy)
        .collect();

    let notes = real_path(dir.path()).join("Notes");
    let expected: Vec<Option<KeptCopy>> = kept
        .iter()
        .map(|kept| {
            Some(KeptCopy::At {
                path: notes.join(file_name(kept)),
            })
        })
        .collect();
    assert_eq!(followed, expected);
}

#[test]
fn a_kept_copy_is_followed_past_a_later_session_that_cant_be_read() {
    let dir = scan_root();
    let journal = journal_dir();
    let (session, kept) = trash_a_duplicate(&dir, journal.path());
    file_into(&dir, journal.path(), "Notes", &kept);
    write(dir.path(), "other.pdf", "unrelated");
    let unrelated = folder_plan(dir.path(), "Misc", FolderChoice::CreateHere, &["other.pdf"]);
    let damaged = run(&unrelated, &all_ids(&unrelated), journal.path())
        .unwrap()
        .session_id
        .unwrap();
    journal_database(journal.path())
        .execute(
            "INSERT INTO records (session_id, record) VALUES (?1, ?2)",
            [damaged.as_str(), r#"{"record":"fromTheFuture"}"#],
        )
        .unwrap();

    assert_eq!(
        kept_copy(&session, journal.path()),
        Some(KeptCopy::At {
            path: real_path(dir.path()).join("Notes").join(file_name(&kept))
        })
    );
}

#[test]
fn a_kept_copy_trashed_then_put_back_and_lost_is_unknown_not_in_the_trash() {
    let dir = scan_root();
    let journal = journal_dir();
    let (session, kept) = trash_a_duplicate(&dir, journal.path());
    let scanned = scan(dir.path(), &empty_config(dir.path())).unwrap();
    let trashing = build_suggested_folders_plan(
        &scanned,
        &[SuggestedFolderChoice {
            under: Vec::new(),
            name: "Old".to_string(),
            choice: FolderChoice::CreateHere,
            files: vec![(real_path(&dir.path().join(&kept)), FileChoice::Trash)],
        }],
    )
    .unwrap();
    let later = run(&trashing, &all_ids(&trashing), journal.path())
        .unwrap()
        .session_id
        .unwrap();
    undo(&later, journal.path()).unwrap();
    fs::remove_file(dir.path().join(&kept)).unwrap();

    assert_eq!(kept_copy(&session, journal.path()), Some(KeptCopy::Unknown));
}

#[cfg(unix)]
#[test]
fn a_scan_root_lock_that_cant_be_opened_is_reported_not_taken_as_free() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scan_root();
    let journal = journal_dir();
    let root = real_path(dir.path());
    drop(lock_scan_root(journal.path(), &root).unwrap());
    let lock = fs::read_dir(journal.path().join("scan-roots"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::set_permissions(&lock, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::File::open(&lock).is_ok() {
        return;
    }

    let busy = busy_scan_root(journal.path(), &root.join("file.txt"));

    assert!(busy.is_err(), "{busy:?}");
}
