mod common;

use std::path::Path;
use std::sync::atomic::AtomicBool;

use common::{
    build_review_plan, build_suggested_folders_plan, empty_config, real_path, scan_root, write,
};
use files_cleaner_core::{
    duplicate_groups, scan, DuplicateChoice, FileChoice, FolderChoice, OperationKind, Plan, Reason,
    SuggestedFolderChoice, SuggestedFolderError,
};

#[test]
fn create_here_plans_the_folder_then_a_move_per_file() {
    let dir = scan_root();
    let root = dir.path();
    let lecture = write(root, "lecture 1.pdf", "one");
    let slides = write(root, "slides.pptx", "two");
    write(root, "unrelated.txt", "three");
    let config = empty_config(root);
    let scan = scan(root, &config).unwrap();
    let root = &scan.root;

    let folder = SuggestedFolderChoice {
        under: Vec::new(),
        name: "CS101".to_string(),
        choice: FolderChoice::CreateHere,
        files: vec![
            (real_path(&lecture), FileChoice::InFolder),
            (real_path(&slides), FileChoice::InFolder),
        ],
    };
    let plan = build_suggested_folders_plan(&scan, &[folder]).unwrap();

    let ops: Vec<(OperationKind, Vec<String>)> = plan
        .operations
        .iter()
        .map(|op| (op.kind, op.destination.clone()))
        .collect();
    let names = |path: &[&str]| path.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(
        ops,
        [
            (OperationKind::CreateFolder, names(&["CS101"])),
            (OperationKind::Move, names(&["CS101", "lecture 1.pdf"])),
            (OperationKind::Move, names(&["CS101", "slides.pptx"])),
        ]
    );
    assert_eq!(
        plan.operations[1].destination_path,
        Some(root.join("CS101").join("lecture 1.pdf"))
    );
    assert!(plan.operations.iter().all(|op| op.reason
        == Reason::SuggestedFolder {
            folder: "CS101".to_string()
        }
        && op.ticked));
}

#[test]
fn one_plan_trashes_copies_moves_folder_files_and_trashes_the_folder_both_empty() {
    let dir = scan_root();
    let root = dir.path();
    // Older and deeper than the Kept Copy, so it is the copy to trash.
    let copy = write(root, "Old/report.pdf", "same");
    let notes = write(root, "Old/notes.txt", "notes");
    let kept = write(root, "report.pdf", "same");
    let config = empty_config(root);
    let scan = scan(root, &config).unwrap();

    let groups = duplicate_groups(
        &scan,
        config.default_copy_rule,
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    assert_eq!(groups.len(), 1);
    let found: Vec<_> = groups[0].copies.iter().map(|c| c.path.clone()).collect();
    assert_eq!(
        found,
        [real_path(&kept), real_path(&copy)],
        "the copy kept by default comes first"
    );
    let duplicates = [DuplicateChoice {
        kept: Some(found[0].clone()),
        trash: vec![found[1].clone()],
    }];
    let folder = SuggestedFolderChoice {
        under: Vec::new(),
        name: "Notes".to_string(),
        choice: FolderChoice::CreateHere,
        files: vec![(real_path(&notes), FileChoice::InFolder)],
    };
    let plan = build_review_plan(&scan, &duplicates, &[folder]).unwrap();

    let ops: Vec<(OperationKind, Vec<String>, &Reason, bool)> = plan
        .operations
        .iter()
        .map(|op| (op.kind, op.relative_path.clone(), &op.reason, op.ticked))
        .collect();
    let names = |path: &[&str]| path.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let notes_folder = Reason::SuggestedFolder {
        folder: "Notes".to_string(),
    };
    let duplicate = Reason::Duplicate {
        kept: Some(names(&["report.pdf"])),
    };
    assert_eq!(
        ops,
        [
            (
                OperationKind::CreateFolder,
                names(&["Notes"]),
                &notes_folder,
                true
            ),
            (
                OperationKind::Move,
                names(&["Old", "notes.txt"]),
                &notes_folder,
                true
            ),
            (
                OperationKind::Trash,
                names(&["Old", "report.pdf"]),
                &duplicate,
                true
            ),
            (
                OperationKind::Trash,
                names(&["Old"]),
                &Reason::EmptiedFolder,
                true
            ),
        ]
    );
}

#[test]
fn add_to_moves_a_file_into_the_folder_and_leaves_one_already_in_it() {
    let dir = scan_root();
    let root = dir.path();
    let loose = write(root, "report.pdf", "one");
    let already = write(root, "Old/notes.pdf", "two");
    let config = empty_config(root);
    let scan = scan(root, &config).unwrap();

    let folder = SuggestedFolderChoice {
        under: Vec::new(),
        name: "Old".to_string(),
        choice: FolderChoice::AddTo {
            folder: scan.root.join("Old"),
        },
        files: vec![
            (real_path(&loose), FileChoice::InFolder),
            (real_path(&already), FileChoice::InFolder),
        ],
    };
    let plan = build_suggested_folders_plan(&scan, &[folder]).unwrap();

    let moves: Vec<_> = plan
        .operations
        .iter()
        .map(|op| (op.kind, op.destination_path.clone()))
        .collect();
    assert_eq!(
        moves,
        [(
            OperationKind::Move,
            Some(scan.root.join("Old").join("report.pdf"))
        )]
    );
}

#[test]
fn a_group_with_no_kept_copy_trashes_every_copy_and_its_reason_names_none() {
    let dir = scan_root();
    let root = dir.path();
    let first = write(root, "report.pdf", "same");
    let second = write(root, "Old/report.pdf", "same");
    let config = empty_config(root);
    let scan = scan(root, &config).unwrap();

    let duplicates = [DuplicateChoice {
        kept: None,
        trash: vec![real_path(&first), real_path(&second)],
    }];
    let plan = build_review_plan(&scan, &duplicates, &[]).unwrap();

    let trashed: Vec<_> = plan
        .operations
        .iter()
        .filter(|op| op.reason == Reason::Duplicate { kept: None })
        .map(|op| (op.kind, op.ticked))
        .collect();
    assert_eq!(
        trashed,
        [(OperationKind::Trash, true), (OperationKind::Trash, true)]
    );
}

#[test]
fn a_file_keeps_the_subfolders_it_was_merged_with_and_the_rest_land_directly_in_the_folder() {
    let dir = scan_root();
    let root = dir.path();
    let nested = write(root, "Old/2023/scan.pdf", "scan");
    let loose = write(root, "Old/notes.txt", "notes");
    write(root, "Work/2023/other.pdf", "other");
    let config = empty_config(root);
    let scan = scan(root, &config).unwrap();
    let work = scan.root.join("Work");

    let folder = SuggestedFolderChoice {
        name: "Work".to_string(),
        choice: FolderChoice::AddTo {
            folder: work.clone(),
        },
        files: vec![
            (real_path(&nested), FileChoice::InFolder),
            (real_path(&loose), FileChoice::InFolder),
        ],
        under: vec![(real_path(&nested), vec!["2023".to_string()])],
    };
    let plan = build_suggested_folders_plan(&scan, &[folder]).unwrap();

    let moves: Vec<_> = plan
        .operations
        .iter()
        .map(|op| (op.kind, op.destination.join("/")))
        .collect();
    assert_eq!(
        moves,
        [
            (OperationKind::Move, "Work/2023/scan.pdf".to_string()),
            (OperationKind::Move, "Work/notes.txt".to_string()),
            (OperationKind::Trash, "".to_string()),
        ]
    );
}

fn create_here(name: &str, files: &[&Path]) -> SuggestedFolderChoice {
    SuggestedFolderChoice {
        under: Vec::new(),
        name: name.to_string(),
        choice: FolderChoice::CreateHere,
        files: files
            .iter()
            .map(|f| (real_path(f), FileChoice::InFolder))
            .collect(),
    }
}

fn kinds_and_destinations(plan: &Plan) -> Vec<(OperationKind, String)> {
    plan.operations
        .iter()
        .map(|op| (op.kind, op.destination.join("/")))
        .collect()
}

#[test]
fn a_suggested_folder_with_no_name_is_refused_and_says_it_needs_one() {
    let dir = scan_root();
    let file = write(dir.path(), "report.pdf", "one");
    let scan = scan(dir.path(), &empty_config(dir.path())).unwrap();

    let err = build_suggested_folders_plan(&scan, &[create_here("  ", &[&file])]).unwrap_err();

    assert_eq!(
        err,
        SuggestedFolderError::EmptyName {
            name: "  ".to_string()
        }
    );
    assert_eq!(err.to_string(), "A Suggested Folder needs a name.");
}

#[test]
fn a_name_with_nothing_safe_left_is_refused_and_named_in_the_message() {
    let dir = scan_root();
    let file = write(dir.path(), "report.pdf", "one");
    let scan = scan(dir.path(), &empty_config(dir.path())).unwrap();

    let err =
        build_suggested_folders_plan(&scan, &[create_here("Work/???", &[&file])]).unwrap_err();

    assert!(
        err.to_string().contains("\u{201c}Work/???\u{201d}"),
        "{err}"
    );
}

#[test]
fn a_new_folder_whose_name_is_taken_gets_a_free_name() {
    let dir = scan_root();
    let file = write(dir.path(), "report.pdf", "one");
    write(dir.path(), "cs101/old.pdf", "old");
    let scan = scan(dir.path(), &empty_config(dir.path())).unwrap();

    let plan = build_suggested_folders_plan(&scan, &[create_here("CS101", &[&file])]).unwrap();

    assert_eq!(
        kinds_and_destinations(&plan),
        [
            (OperationKind::CreateFolder, "CS101 (1)".to_string()),
            (OperationKind::Move, "CS101 (1)/report.pdf".to_string()),
        ]
    );
}

#[test]
fn two_files_of_one_name_moved_into_one_folder_both_keep_a_name() {
    let dir = scan_root();
    let first = write(dir.path(), "A/notes.txt", "one");
    let second = write(dir.path(), "B/notes.txt", "two");
    let scan = scan(dir.path(), &empty_config(dir.path())).unwrap();

    let plan =
        build_suggested_folders_plan(&scan, &[create_here("Notes", &[&first, &second])]).unwrap();

    let moved: Vec<String> = plan
        .operations
        .iter()
        .filter(|op| op.kind == OperationKind::Move)
        .map(|op| op.destination.join("/"))
        .collect();
    assert_eq!(moved, ["Notes/notes.txt", "Notes/notes (1).txt"]);
}

#[test]
fn folders_nested_under_one_new_folder_make_it_once() {
    let dir = scan_root();
    let report = write(dir.path(), "report.pdf", "one");
    let slides = write(dir.path(), "slides.pptx", "two");
    let scan = scan(dir.path(), &empty_config(dir.path())).unwrap();

    let plan = build_suggested_folders_plan(
        &scan,
        &[
            create_here("Work/Reports", &[&report]),
            create_here("work/Slides", &[&slides]),
        ],
    )
    .unwrap();

    assert_eq!(
        kinds_and_destinations(&plan),
        [
            (OperationKind::CreateFolder, "Work".to_string()),
            (OperationKind::CreateFolder, "Work/Reports".to_string()),
            (OperationKind::CreateFolder, "Work/Slides".to_string()),
            (OperationKind::Move, "Work/Reports/report.pdf".to_string()),
            (OperationKind::Move, "Work/Slides/slides.pptx".to_string()),
        ]
    );
}

#[test]
fn a_folder_nested_under_one_that_already_exists_is_made_inside_it() {
    let dir = scan_root();
    let report = write(dir.path(), "report.pdf", "one");
    write(dir.path(), "Work/old.pdf", "old");
    let scan = scan(dir.path(), &empty_config(dir.path())).unwrap();

    let plan =
        build_suggested_folders_plan(&scan, &[create_here("WORK/Reports", &[&report])]).unwrap();

    assert_eq!(
        kinds_and_destinations(&plan),
        [
            (OperationKind::CreateFolder, "Work/Reports".to_string()),
            (OperationKind::Move, "Work/Reports/report.pdf".to_string()),
        ]
    );
}

#[test]
fn a_file_taken_out_stays_and_one_marked_trash_is_trashed_for_the_folder() {
    let dir = scan_root();
    let kept = write(dir.path(), "report.pdf", "one");
    let out = write(dir.path(), "personal.pdf", "two");
    let junk = write(dir.path(), "junk.pdf", "three");
    let scan = scan(dir.path(), &empty_config(dir.path())).unwrap();
    let folder = SuggestedFolderChoice {
        under: Vec::new(),
        name: "Work".to_string(),
        choice: FolderChoice::CreateHere,
        files: vec![
            (real_path(&kept), FileChoice::InFolder),
            (real_path(&out), FileChoice::TakeOut),
            (real_path(&junk), FileChoice::Trash),
        ],
    };

    let plan = build_suggested_folders_plan(&scan, &[folder]).unwrap();

    let ops: Vec<(OperationKind, String, &Reason)> = plan
        .operations
        .iter()
        .map(|op| (op.kind, op.relative_path.join("/"), &op.reason))
        .collect();
    let work = Reason::SuggestedFolder {
        folder: "Work".to_string(),
    };
    assert_eq!(
        ops,
        [
            (OperationKind::CreateFolder, "Work".to_string(), &work),
            (OperationKind::Trash, "junk.pdf".to_string(), &work),
            (OperationKind::Move, "report.pdf".to_string(), &work),
        ]
    );
}

#[test]
fn a_copy_trashed_as_a_duplicate_is_left_out_of_its_folder() {
    let dir = scan_root();
    let kept = write(dir.path(), "report.pdf", "same");
    let copy = write(dir.path(), "Old/report.pdf", "same");
    let scan = scan(dir.path(), &empty_config(dir.path())).unwrap();
    let duplicates = [DuplicateChoice {
        kept: Some(real_path(&kept)),
        trash: vec![real_path(&copy)],
    }];

    let plan = build_review_plan(
        &scan,
        &duplicates,
        &[create_here("Reports", &[&kept, &copy])],
    )
    .unwrap();

    let ops: Vec<(OperationKind, String)> = plan
        .operations
        .iter()
        .map(|op| (op.kind, op.relative_path.join("/")))
        .collect();
    assert_eq!(
        ops,
        [
            (OperationKind::CreateFolder, "Reports".to_string()),
            (OperationKind::Trash, "Old/report.pdf".to_string()),
            (OperationKind::Move, "report.pdf".to_string()),
            (OperationKind::Trash, "Old".to_string()),
        ]
    );
}
