mod common;

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use common::{
    build_review_plan, empty_config, journal_dir, real_path, redo_operations, run, scan_root, undo,
    undo_operations, write, FakeTrash,
};
use files_cleaner_core::{
    self as core, safe_folder_name, scan, session_details, DuplicateChoice, FileChoice,
    FolderChoice, OsTrash, Plan, SuggestedFolderChoice,
};
use proptest::prelude::*;
use proptest::test_runner::Config as ProptestConfig;

/// Real folders on disk, so few cases keep the suite fast.
const DISK_CASES: u32 = 64;

/// One folder is named like the Suggested Folder, so its name clashes.
const FOLDERS: &[&str] = &["", "a", "b", "a/c", "Sorted"];
/// Two differ only in letter case, and one has a Clash Suffix already.
const NAMES: &[&str] = &["one.txt", "One.TXT", "two.pdf", "notes", "x (1).txt"];
/// Few, so duplicates are common.
const CONTENTS: &[&str] = &["same", "other", "third"];

#[derive(Debug, Clone)]
struct Tree(Vec<(String, &'static str)>);

fn tree() -> impl Strategy<Value = Tree> {
    let file = (
        proptest::sample::select(FOLDERS),
        proptest::sample::select(NAMES),
        proptest::sample::select(CONTENTS),
    );
    prop::collection::vec(file, 1..=10).prop_map(|files| {
        let mut seen = std::collections::HashSet::new();
        let files = files
            .into_iter()
            .map(|(folder, name, contents)| {
                let path = if folder.is_empty() {
                    name.to_string()
                } else {
                    format!("{folder}/{name}")
                };
                (path, contents)
            })
            // macOS and Windows ignore letter case.
            .filter(|(path, _)| seen.insert(path.to_lowercase()))
            .collect();
        Tree(files)
    })
}

impl Tree {
    fn make(&self) -> tempfile::TempDir {
        let root = scan_root();
        for (path, contents) in &self.0 {
            write(root.path(), path, contents);
        }
        root
    }
}

/// Which part of the Plan to build and approve, one bit per item.
#[derive(Debug, Clone, Copy)]
struct Choices {
    trash: u16,
    into_folder: u16,
    approve: u64,
}

fn choices() -> impl Strategy<Value = Choices> {
    (any::<u16>(), any::<u16>(), any::<u64>()).prop_map(|(trash, into_folder, approve)| Choices {
        trash,
        into_folder,
        approve,
    })
}

fn bit(mask: u64, i: usize) -> bool {
    mask >> (i % 64) & 1 == 1
}

/// Duplicates to trash, a Suggested Folder to move files into, and the Empty
/// Folders that leaves, built from what is on disk now.
fn plan_for(root: &Path, choices: Choices) -> Plan {
    let scanned = scan(root, &empty_config(root)).unwrap();
    let mut by_contents: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    for entry in &scanned.entries {
        let contents = fs::read_to_string(&entry.path).unwrap();
        by_contents
            .entry(contents)
            .or_default()
            .push(entry.path.clone());
    }
    let mut copies = 0;
    let duplicates: Vec<DuplicateChoice> = by_contents
        .values()
        .filter(|paths| paths.len() > 1)
        .map(|paths| DuplicateChoice {
            kept: Some(paths[0].clone()),
            trash: paths[1..]
                .iter()
                .filter(|_| {
                    copies += 1;
                    bit(choices.trash.into(), copies)
                })
                .cloned()
                .collect(),
        })
        .collect();
    let files: Vec<(PathBuf, FileChoice)> = scanned
        .entries
        .iter()
        .enumerate()
        .filter(|(i, _)| bit(choices.into_folder.into(), *i))
        .map(|(_, entry)| (real_path(&entry.path), FileChoice::InFolder))
        .collect();
    let folders = if files.is_empty() {
        Vec::new()
    } else {
        vec![SuggestedFolderChoice {
            name: "Sorted".to_string(),
            choice: FolderChoice::CreateHere,
            files,
            under: Vec::new(),
        }]
    };
    build_review_plan(&scanned, &duplicates, &folders).unwrap()
}

/// By position, since a Create Folder's ID holds its full path, which differs
/// between two copies of a tree.
fn approved(plan: &Plan, choices: Choices) -> Vec<String> {
    plan.operations
        .iter()
        .enumerate()
        .filter(|(i, _)| bit(choices.approve, *i))
        .map(|(_, op)| op.id.clone())
        .collect()
}

/// Folders as `None`.
fn snapshot(root: &Path) -> BTreeMap<String, Option<String>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for child in fs::read_dir(&folder).unwrap() {
            let path = child.unwrap().path();
            let relative = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if path.is_dir() {
                found.insert(relative, None);
                folders.push(path);
            } else {
                found.insert(relative, Some(fs::read_to_string(&path).unwrap()));
            }
        }
    }
    found
}

fn fake_trash(journal: &Path) -> PathBuf {
    journal.join("fake-trash")
}

/// How many files hold each text, in the Scan Root and the fake Trash together.
fn every_file(root: &Path, journal: &Path) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for folder in [root.to_path_buf(), fake_trash(journal)] {
        if !folder.exists() {
            continue;
        }
        for contents in snapshot(&folder).into_values().flatten() {
            *counts.entry(contents).or_default() += 1;
        }
    }
    counts
}

fn run_approved(root: &Path, journal: &Path, choices: Choices) -> Option<String> {
    let plan = plan_for(root, choices);
    run(&plan, &approved(&plan, choices), journal)
        .unwrap()
        .session_id
}

fn operation_ids(session: &str, journal: &Path) -> Vec<String> {
    session_details(session, journal)
        .unwrap()
        .operations
        .into_iter()
        .map(|op| op.id)
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(DISK_CASES))]

    #[test]
    fn run_then_undo_leaves_the_disk_as_it_was(tree in tree(), choices in choices()) {
        let root = tree.make();
        let journal = journal_dir();
        let before = snapshot(root.path());

        if let Some(session) = run_approved(root.path(), journal.path(), choices) {
            undo(&session, journal.path()).unwrap();
        }

        prop_assert_eq!(snapshot(root.path()), before);
    }

    #[test]
    fn run_undo_and_redo_end_as_a_plain_run_does(tree in tree(), choices in choices()) {
        let (plain, redone) = (tree.make(), tree.make());
        let (plain_journal, redone_journal) = (journal_dir(), journal_dir());
        run_approved(plain.path(), plain_journal.path(), choices);

        if let Some(session) = run_approved(redone.path(), redone_journal.path(), choices) {
            undo(&session, redone_journal.path()).unwrap();
            let ids = operation_ids(&session, redone_journal.path());
            redo_operations(&session, &ids, redone_journal.path()).unwrap();
        }

        prop_assert_eq!(snapshot(redone.path()), snapshot(plain.path()));
    }

    #[test]
    fn after_any_run_every_file_is_on_disk_or_in_the_trash_unchanged(
        tree in tree(),
        choices in choices(),
    ) {
        let root = tree.make();
        let journal = journal_dir();
        let before = every_file(root.path(), journal.path());

        run_approved(root.path(), journal.path(), choices);

        prop_assert_eq!(every_file(root.path(), journal.path()), before);
    }
}

#[derive(Debug, Clone)]
enum Step {
    Run(Choices),
    /// Stops once the `at`th item has gone to the Trash, or with 0 after the
    /// first Operation of any kind.
    CancelledRun(Choices, usize),
    /// Sessions are picked by position, wrapping round the ones there are.
    UndoAll(usize),
    UndoOne(usize, usize),
    Redo(usize),
    /// Outside the app: a new file takes the name a file of the tree had.
    NewFileTakesName(usize),
    /// Outside the app: a file now on disk is written over.
    EditFile(usize),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        choices().prop_map(Step::Run),
        (choices(), 0..4usize).prop_map(|(choices, at)| Step::CancelledRun(choices, at)),
        any::<usize>().prop_map(Step::UndoAll),
        (any::<usize>(), any::<usize>()).prop_map(|(s, op)| Step::UndoOne(s, op)),
        any::<usize>().prop_map(Step::Redo),
        any::<usize>().prop_map(Step::NewFileTakesName),
        any::<usize>().prop_map(Step::EditFile),
    ]
}

struct CancelsAt<'a> {
    trash: FakeTrash,
    at: usize,
    trashed: Cell<usize>,
    cancel: &'a AtomicBool,
}

impl OsTrash for CancelsAt<'_> {
    fn blocked(&self, folder: &Path) -> Option<String> {
        self.trash.blocked(folder)
    }

    fn trash(&self, path: &Path) -> Result<PathBuf, String> {
        self.trashed.set(self.trashed.get() + 1);
        if self.trashed.get() == self.at {
            self.cancel.store(true, Ordering::Relaxed);
        }
        self.trash.trash(path)
    }

    fn put_back(&self, landed: &Path, to: &Path) -> Result<(), String> {
        self.trash.put_back(landed, to)
    }
}

fn files_on_disk(root: &Path) -> Vec<String> {
    snapshot(root)
        .into_iter()
        .filter_map(|(path, contents)| contents.map(|_| path))
        .collect()
}

/// Steps the app refuses, such as undoing an older Session under a newer one,
/// return an error; the invariant must hold all the same.
fn take(
    step: &Step,
    n: usize,
    tree: &Tree,
    root: &Path,
    journal: &Path,
    sessions: &mut Vec<String>,
    expected: &mut HashMap<String, usize>,
) {
    let session = |i: usize| (!sessions.is_empty()).then(|| sessions[i % sessions.len()].clone());
    match *step {
        Step::Run(choices) => sessions.extend(run_approved(root, journal, choices)),
        Step::CancelledRun(choices, at) => {
            let plan = plan_for(root, choices);
            let cancel = AtomicBool::new(false);
            let trash = CancelsAt {
                trash: FakeTrash::new(journal),
                at,
                trashed: Cell::new(0),
                cancel: &cancel,
            };
            let summary = core::run_with_progress(
                &plan,
                &approved(&plan, choices),
                journal,
                &trash,
                &cancel,
                |_| {
                    if at == 0 {
                        cancel.store(true, Ordering::Relaxed);
                    }
                },
            )
            .unwrap();
            sessions.extend(summary.session_id);
        }
        Step::UndoAll(i) => {
            if let Some(id) = session(i) {
                let _ = undo(&id, journal);
            }
        }
        Step::UndoOne(i, op) => {
            if let Some(id) = session(i) {
                let ids = operation_ids(&id, journal);
                if !ids.is_empty() {
                    let _ = undo_operations(&id, &[ids[op % ids.len()].clone()], journal);
                }
            }
        }
        Step::Redo(i) => {
            if let Some(id) = session(i) {
                let _ = redo_operations(&id, &operation_ids(&id, journal), journal);
            }
        }
        Step::NewFileTakesName(i) => {
            let (path, _) = &tree.0[i % tree.0.len()];
            let taken = files_on_disk(root)
                .iter()
                .any(|on_disk| on_disk.eq_ignore_ascii_case(path));
            let place = root.join(path);
            if !taken && !place.exists() {
                let contents = format!("new {n}");
                write(root, path, &contents);
                *expected.entry(contents).or_default() += 1;
            }
        }
        Step::EditFile(i) => {
            let files = files_on_disk(root);
            if !files.is_empty() {
                let path = root.join(&files[i % files.len()]);
                let old = fs::read_to_string(&path).unwrap();
                let contents = format!("edited {n}");
                fs::write(&path, &contents).unwrap();
                *expected.get_mut(&old).unwrap() -= 1;
                *expected.entry(contents).or_default() += 1;
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(DISK_CASES))]

    #[test]
    fn whatever_the_order_of_steps_no_file_is_lost_or_overwritten(
        tree in tree(),
        steps in prop::collection::vec(step(), 1..=8),
    ) {
        let root = tree.make();
        let journal = journal_dir();
        let mut sessions = Vec::new();
        let mut expected: HashMap<String, usize> =
            every_file(root.path(), journal.path()).into_iter().collect();

        for (n, step) in steps.iter().enumerate() {
            take(step, n, &tree, root.path(), journal.path(), &mut sessions, &mut expected);

            expected.retain(|_, count| *count > 0);
            let found: HashMap<String, usize> =
                every_file(root.path(), journal.path()).into_iter().collect();
            prop_assert_eq!(found, expected.clone(), "after step {} ({:?})", n, step);
        }
    }
}

proptest! {
    #[test]
    fn a_safe_folder_name_stays_the_same_when_made_safe_again(
        name in prop_oneof![
            any::<String>(),
            "[ .a-zA-Z0-9:*?<>|\"/\\\\\u{0}\u{7f}漢😀]{0,120}",
            "(CON|con|Lpt1|nul|AUX)[ .]{0,3}[a-z]{0,3}[ .]{0,3}",
        ]
    ) {
        if let Some(safe) = safe_folder_name(&name) {
            prop_assert_eq!(safe_folder_name(&safe), Some(safe.clone()));
        }
    }
}
