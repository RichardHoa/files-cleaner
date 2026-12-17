mod common;

use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, UNIX_EPOCH};

use common::{
    build_plan, build_plan_with_progress, config, empty_config, real_path, scan_root, symlink,
    write, FakeTrash,
};

use files_cleaner_core::{
    build_emptied_folders_plan, different_disks, duplicate_groups, scan, OperationKind, Plan,
    Reason,
};

fn set_modified(path: &Path, secs: u64) {
    let time = UNIX_EPOCH + Duration::from_secs(secs);
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

fn plan_for(root: &Path) -> Plan {
    let config = empty_config(root);
    build_plan(&scan(root, &config).unwrap(), &config)
}

fn trashed(plan: &Plan) -> Vec<String> {
    let mut paths: Vec<String> = plan
        .operations
        .iter()
        .filter(|op| op.kind == OperationKind::Trash && op.reason != Reason::EmptiedFolder)
        .map(|op| op.relative_path.join("/"))
        .collect();
    paths.sort();
    paths
}

#[test]
fn a_cancelled_search_finds_no_duplicate_groups() {
    let dir = scan_root();
    write(dir.path(), "a.pdf", "same contents");
    write(dir.path(), "b.pdf", "same contents");
    let config = empty_config(dir.path());
    let scan = scan(dir.path(), &config).unwrap();

    let groups = duplicate_groups(
        &scan,
        config.default_copy_rule,
        &AtomicBool::new(true),
        |_| {},
    );

    assert!(groups.is_none());
}

#[test]
fn with_the_oldest_rule_the_oldest_copy_comes_first() {
    let dir = scan_root();
    let newer = write(dir.path(), "newer.pdf", "same contents");
    let oldest = write(dir.path(), "oldest.pdf", "same contents");
    set_modified(&newer, 5_000);
    set_modified(&oldest, 4_000);
    let config = config(r#"{ "defaultCopyRule": "oldest" }"#, dir.path());
    let scan = scan(dir.path(), &config).unwrap();

    let groups = duplicate_groups(
        &scan,
        config.default_copy_rule,
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();

    assert_eq!(groups.len(), 1);
    let names: Vec<_> = groups[0]
        .copies
        .iter()
        .map(|copy| copy.relative_path.join("/"))
        .collect();
    assert_eq!(names, ["oldest.pdf", "newer.pdf"]);
}

#[test]
fn trashes_every_copy_but_the_keeper_even_when_renamed() {
    let dir = scan_root();
    let keeper = write(dir.path(), "report.pdf", "same contents");
    let older = write(dir.path(), "old/report (1).pdf", "same contents");
    let oldest = write(dir.path(), "renamed.pdf", "same contents");
    set_modified(&keeper, 3_000);
    set_modified(&older, 2_000);
    set_modified(&oldest, 1_000);
    write(dir.path(), "unique.pdf", "different contents");

    assert_eq!(
        trashed(&plan_for(dir.path())),
        ["old/report (1).pdf", "renamed.pdf"]
    );
}

#[test]
fn finding_duplicates_reports_comparing_files_then_checking_bytes() {
    let dir = scan_root();
    write(dir.path(), "a.txt", "same contents");
    write(dir.path(), "b.txt", "same contents");
    write(dir.path(), "unique.txt", "a different size");
    let config = empty_config(dir.path());
    let mut reports = Vec::new();

    build_plan_with_progress(&scan(dir.path(), &config).unwrap(), &config, |p| {
        reports.push((p.phase, p.finished, p.total))
    });

    let phases: Vec<String> = reports
        .iter()
        .map(|(phase, finished, total)| format!("{phase:?} {finished}/{total}"))
        .collect();
    // Only the two files of the same size are read: two files, then their 26 bytes.
    assert_eq!(phases, ["Comparing 0/2", "Checking 0/26"]);
}

#[test]
fn files_of_the_same_size_with_different_contents_are_not_duplicates() {
    let dir = scan_root();
    write(dir.path(), "a.txt", "aaaa");
    write(dir.path(), "b.txt", "bbbb");
    // Same size, same start and end, different middle: only the full hash tells.
    let big = |middle: u8| {
        let mut bytes = vec![b'x'; 300_000];
        bytes[150_000] = middle;
        String::from_utf8(bytes).unwrap()
    };
    write(dir.path(), "big1.bin", &big(b'1'));
    write(dir.path(), "big2.bin", &big(b'2'));

    assert!(trashed(&plan_for(dir.path())).is_empty());
}

#[test]
fn empty_files_and_packages_are_never_duplicates() {
    let dir = scan_root();
    write(dir.path(), "empty1.txt", "");
    write(dir.path(), "empty2.txt", "");
    write(dir.path(), "One.app/Contents/x.txt", "same");
    write(dir.path(), "Two.app/Contents/x.txt", "same");

    assert!(trashed(&plan_for(dir.path())).is_empty());
}

#[test]
fn the_keeper_is_the_newest_by_modified_date() {
    let dir = scan_root();
    let newer = write(dir.path(), "z/deep/newer.txt", "copy");
    let older = write(dir.path(), "older.txt", "copy");
    set_modified(&newer, 5_000);
    set_modified(&older, 4_000);

    assert_eq!(trashed(&plan_for(dir.path())), ["older.txt"]);
}

/// Created dates can't be set on disk, so they are set on the scanned entries.
fn plan_with_dates(root: &Path, dates: &[(&str, i64, Option<i64>)]) -> Plan {
    let config = empty_config(root);
    let mut result = scan(root, &config).unwrap();
    for entry in &mut result.entries {
        let relative = entry.relative_path.join("/");
        let (_, modified, created) = dates.iter().find(|(path, ..)| *path == relative).unwrap();
        entry.modified = *modified;
        entry.created = *created;
    }
    build_plan(&result, &config)
}

#[test]
fn equal_modified_dates_keep_the_latest_created() {
    let dir = scan_root();
    write(dir.path(), "a.txt", "copy");
    write(dir.path(), "folder/b.txt", "copy");

    let plan = plan_with_dates(
        dir.path(),
        &[("a.txt", 1_000, Some(1)), ("folder/b.txt", 1_000, Some(2))],
    );

    assert_eq!(trashed(&plan), ["a.txt"]);
}

#[test]
fn equal_dates_keep_the_shortest_path_then_the_first_alphabetically() {
    let dir = scan_root();
    write(dir.path(), "folder/a.txt", "copy");
    write(dir.path(), "c.txt", "copy");
    write(dir.path(), "b.txt", "copy");

    let plan = plan_with_dates(
        dir.path(),
        &[
            ("folder/a.txt", 1_000, Some(5)),
            ("c.txt", 1_000, Some(5)),
            ("b.txt", 1_000, Some(5)),
        ],
    );

    assert_eq!(trashed(&plan), ["c.txt", "folder/a.txt"]);
}

#[test]
fn a_missing_created_date_skips_to_the_next_tie_break() {
    let dir = scan_root();
    write(dir.path(), "folder/a.txt", "copy");
    write(dir.path(), "b.txt", "copy");

    let plan = plan_with_dates(
        dir.path(),
        &[("folder/a.txt", 1_000, Some(9)), ("b.txt", 1_000, None)],
    );

    assert_eq!(trashed(&plan), ["folder/a.txt"]);
}

#[test]
fn rules_and_the_old_duplicate_handling_setting_are_ignored() {
    let dir = scan_root();
    let keeper = write(dir.path(), "a.txt", "copy");
    let copy = write(dir.path(), "b.txt", "copy");
    set_modified(&keeper, 2_000);
    set_modified(&copy, 1_000);
    write(dir.path(), "setup.dmg", "installer");

    for handling in ["trash", "leave", "followRules"] {
        let config = config(
            &format!(
                r#"{{ "duplicates": "{handling}", "rules": [
                  {{ "name": "Everything", "match": {{ "nameGlob": "*" }}, "then": {{ "moveTo": "Sorted" }} }}
                ] }}"#
            ),
            dir.path(),
        );
        let plan = build_plan(&scan(dir.path(), &config).unwrap(), &config);
        assert_eq!(trashed(&plan), ["b.txt"], "{handling}");
        assert_eq!(plan.operations.len(), 1, "{handling}");
    }
}

#[test]
fn operation_ids_are_stable_between_plans() {
    let dir = scan_root();
    write(dir.path(), "a.txt", "copy");
    write(dir.path(), "b.txt", "copy");
    write(dir.path(), "c.txt", "copy");

    let ids = |plan: Plan| {
        plan.operations
            .into_iter()
            .map(|op| op.id)
            .collect::<Vec<_>>()
    };
    let first = ids(plan_for(dir.path()));
    assert_eq!(first.len(), 2);
    assert_eq!(first, ids(plan_for(dir.path())));
}

#[test]
fn each_trashed_copy_has_no_destination_and_names_its_kept_copy() {
    let dir = scan_root();
    let keeper = write(dir.path(), "keep/report.pdf", "copy");
    let copy = write(dir.path(), "sub/copy.pdf", "copy");
    let top = write(dir.path(), "top.pdf", "copy");
    set_modified(&keeper, 3_000);
    set_modified(&copy, 2_000);
    set_modified(&top, 1_000);
    let older = write(dir.path(), "a.txt", "other");
    let newer = write(dir.path(), "b.txt", "other");
    set_modified(&older, 1_000);
    set_modified(&newer, 2_000);

    let plan = plan_for(dir.path());
    let summary: Vec<(String, String, String)> = plan
        .operations
        .iter()
        .filter(|op| op.reason != Reason::EmptiedFolder)
        .map(|op| {
            let Reason::Duplicate { kept: Some(kept) } = &op.reason else {
                panic!("{:?} isn't a duplicate", op.reason)
            };
            (
                op.relative_path.join("/"),
                op.destination.join("/"),
                kept.join("/"),
            )
        })
        .collect();

    let trashed = |path: &str, keeper: &str| (path.to_string(), String::new(), keeper.to_string());
    assert_eq!(
        summary,
        [
            trashed("a.txt", "b.txt"),
            trashed("sub/copy.pdf", "keep/report.pdf"),
            trashed("top.pdf", "keep/report.pdf")
        ]
    );
}

#[test]
fn one_copy_missing_its_created_date_skips_that_tie_break_for_the_whole_group() {
    let dir = scan_root();
    write(dir.path(), "a/x/long.txt", "copy");
    write(dir.path(), "b/mid.txt", "copy");
    write(dir.path(), "c.txt", "copy");

    // Comparing created dates only where both are known would make the Keeper
    // depend on scan order.
    let plan = plan_with_dates(
        dir.path(),
        &[
            ("a/x/long.txt", 1_000, Some(2)),
            ("b/mid.txt", 1_000, None),
            ("c.txt", 1_000, Some(1)),
        ],
    );

    assert_eq!(
        trashed(&plan),
        ["a/x/long.txt", "b/mid.txt"],
        "the shortest path is kept"
    );
}

#[test]
#[cfg(unix)]
fn hard_links_to_the_same_data_are_one_file_not_duplicates() {
    let dir = scan_root();
    let original = write(dir.path(), "report.pdf", "same contents");
    fs::hard_link(&original, dir.path().join("linked.pdf")).unwrap();

    assert!(trashed(&plan_for(dir.path())).is_empty());
}

#[test]
#[cfg(unix)]
fn a_hard_link_still_counts_once_beside_a_real_copy() {
    let dir = scan_root();
    let original = write(dir.path(), "report.pdf", "same contents");
    fs::hard_link(&original, dir.path().join("linked.pdf")).unwrap();
    let copy = write(dir.path(), "copy.pdf", "same contents");
    set_modified(&original, 5_000);
    set_modified(&copy, 4_000);

    assert_eq!(trashed(&plan_for(dir.path())), ["copy.pdf"]);
}

#[test]
fn a_symlink_is_never_a_duplicate_of_the_file_it_points_to() {
    let dir = scan_root();
    write(dir.path(), "report.pdf", "same contents");
    symlink(
        dir.path().join("report.pdf"),
        dir.path().join("shortcut.pdf"),
    );

    assert!(trashed(&plan_for(dir.path())).is_empty());
}

fn emptied_folders_plan(root: &Path, folders: &[&str], trash: &FakeTrash) -> (Plan, Vec<String>) {
    let scan = scan(root, &empty_config(root)).unwrap();
    let folders: Vec<_> = folders.iter().map(|f| scan.root.join(f)).collect();
    let plan = build_emptied_folders_plan(&scan, trash, &folders);
    let mut trashed: Vec<String> = plan
        .operations
        .iter()
        .map(|op| op.relative_path.join("/"))
        .collect();
    trashed.sort();
    (plan, trashed)
}

#[test]
fn the_emptied_folders_plan_trashes_only_folders_still_empty() {
    let dir = scan_root();
    let root = dir.path();
    for folder in ["Empty", "Refilled", "Outer/Inner"] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    write(root, "Metadata/.DS_Store", "");
    write(root, "keep.txt", "keep");
    let scanned = scan(root, &empty_config(root)).unwrap();
    write(root, "Refilled/new.txt", "arrived after the scan");
    let folders: Vec<_> = ["Empty", "Refilled", "Outer", "Outer/Inner", "Metadata"]
        .iter()
        .map(|f| scanned.root.join(f))
        .collect();

    let plan = build_emptied_folders_plan(&scanned, &FakeTrash::new(Path::new("")), &folders);

    let mut trashed: Vec<(String, OperationKind, &Reason, bool)> = plan
        .operations
        .iter()
        .map(|op| (op.relative_path.join("/"), op.kind, &op.reason, op.ticked))
        .collect();
    trashed.sort_by(|a, b| a.0.cmp(&b.0));
    let emptied = |path: &str| {
        (
            path.to_string(),
            OperationKind::Trash,
            &Reason::EmptiedFolder,
            true,
        )
    };
    assert_eq!(
        trashed,
        [emptied("Empty"), emptied("Metadata"), emptied("Outer")]
    );
}

#[test]
fn an_empty_folder_on_a_drive_with_no_trash_is_listed_but_cant_be_ticked() {
    let dir = scan_root();
    fs::create_dir_all(dir.path().join("Empty")).unwrap();
    let mut trash = FakeTrash::new(Path::new(""));
    trash.blocks = vec![real_path(dir.path())];

    let (plan, trashed) = emptied_folders_plan(dir.path(), &["Empty"], &trash);

    assert_eq!(trashed, ["Empty"]);
    let op = &plan.operations[0];
    assert!(!op.ticked);
    assert_eq!(op.error.as_deref(), Some("This drive has no Trash"));
}

#[test]
fn paths_whose_disk_cant_be_told_count_as_on_the_same_disk() {
    assert!(!different_disks(
        Path::new("no-such-folder/file.txt"),
        Path::new("another-missing-folder")
    ));
}
