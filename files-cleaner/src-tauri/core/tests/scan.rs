mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use common::{empty_config, real_path, scan_root, symlink, write};
use files_cleaner_core::{scan, scan_with_progress, ScanError, ScanResult};

fn relative_paths(result: &ScanResult, root: &Path) -> Vec<String> {
    let root = real_path(root);
    let mut paths: Vec<String> = result
        .entries
        .iter()
        .map(|e| {
            let relative = e.path.strip_prefix(&root).unwrap();
            assert_eq!(
                relative,
                e.relative_path.iter().collect::<PathBuf>(),
                "{}",
                e.path.display()
            );
            e.relative_path.join("/")
        })
        .collect();
    paths.sort();
    paths
}

#[test]
fn lists_every_file_in_every_subfolder() {
    let dir = scan_root();
    write(dir.path(), "report.pdf", "pdf");
    write(dir.path(), "a/notes.txt", "notes");
    write(dir.path(), "a/b/c/deep.pptx", "slides");

    let result = scan(dir.path(), &empty_config(dir.path())).unwrap();

    assert_eq!(
        relative_paths(&result, dir.path()),
        ["a/b/c/deep.pptx", "a/notes.txt", "report.pdf"]
    );
}

#[test]
fn reports_name_extension_size_and_dates() {
    let dir = scan_root();
    let path = write(dir.path(), "docs/Lecture 3.PPTX", "twelve bytes");
    // 2024-03-05T10:00:00Z
    let modified = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_709_632_800);
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified)
        .unwrap();

    let result = scan(dir.path(), &empty_config(dir.path())).unwrap();

    let lecture = result
        .entries
        .iter()
        .find(|e| e.name == "Lecture 3.PPTX")
        .unwrap();
    assert_eq!(lecture.extension, "PPTX");
    assert_eq!(lecture.size, 12);
    assert_eq!(lecture.modified, 1_709_632_800_000);
    // Some Linux file systems don't record when a file was created.
    #[cfg(not(target_os = "linux"))]
    assert!(lecture.created.is_some());
    assert!(!lecture.is_package);
}

#[test]
fn lists_files_with_no_extension_and_counts_them() {
    let dir = scan_root();
    write(dir.path(), "notes.txt", "n");
    write(dir.path(), "Makefile", "all:");
    write(dir.path(), "bin/tool", "binary");
    write(dir.path(), "trailing.", "dot");

    let result = scan(dir.path(), &empty_config(dir.path())).unwrap();

    // Windows drops a trailing dot from a file name when it creates the file.
    #[cfg(not(windows))]
    let trailing = "trailing.";
    #[cfg(windows)]
    let trailing = "trailing";
    assert_eq!(
        relative_paths(&result, dir.path()),
        ["Makefile", "bin/tool", "notes.txt", trailing]
    );
    let makefile = result
        .entries
        .iter()
        .find(|e| e.name == "Makefile")
        .unwrap();
    assert_eq!(makefile.extension, "");
    assert_eq!(
        result.no_extension, 3,
        "a name ending in a dot has no extension either"
    );
}

#[test]
fn reports_progress_ending_with_the_final_counts() {
    let dir = scan_root();
    write(dir.path(), "a.txt", "a");
    write(dir.path(), "sub/b.txt", "b");
    write(dir.path(), "sub/deeper/c.txt", "c");
    write(dir.path(), "node_modules/x/index.js", "js");
    let mut reports = Vec::new();

    let result = scan_with_progress(
        dir.path(),
        &empty_config(dir.path()),
        &AtomicBool::new(false),
        |p| reports.push(p),
    )
    .unwrap();

    let last = reports.last().expect("at least one progress report");
    assert_eq!(last.found, 3);
    assert_eq!(last.folders, 3, "the Scan Root, sub and sub/deeper");
    assert_eq!(last.skipped, 1);
    assert_eq!(last.current, result.root);
    assert_eq!(result.entries.len(), 3);
}

#[test]
fn a_cancelled_scan_lists_nothing() {
    let dir = scan_root();
    write(dir.path(), "a.txt", "a");
    write(dir.path(), "sub/b.txt", "b");

    let result = scan_with_progress(
        dir.path(),
        &empty_config(dir.path()),
        &AtomicBool::new(true),
        |_| {},
    );

    assert!(matches!(result, Err(ScanError::Cancelled)));
}

#[test]
fn never_follows_symlinks() {
    let outside = scan_root();
    write(outside.path(), "elsewhere/secret.txt", "outside the root");
    let dir = scan_root();
    write(dir.path(), "real.txt", "real");
    symlink(dir.path().join("real.txt"), dir.path().join("link.txt"));
    symlink(
        outside.path().join("elsewhere"),
        dir.path().join("elsewhere"),
    );
    symlink(dir.path(), dir.path().join("loop"));

    let result = scan(dir.path(), &empty_config(dir.path())).unwrap();

    assert_eq!(relative_paths(&result, dir.path()), ["real.txt"]);
}

#[test]
fn skips_hidden_files_and_folders() {
    let dir = scan_root();
    write(dir.path(), "visible.txt", "v");
    write(dir.path(), ".env", "secret");
    write(dir.path(), ".cache/inside.txt", "c");
    write(dir.path(), "sub/.hidden.txt", "h");

    let result = scan(dir.path(), &empty_config(dir.path())).unwrap();

    assert_eq!(relative_paths(&result, dir.path()), ["visible.txt"]);
}

#[test]
fn lists_the_folders_directly_in_the_scan_root_even_empty_ones() {
    let dir = scan_root();
    write(dir.path(), "Work/2023/report.pdf", "pdf");
    fs::create_dir(dir.path().join("Empty")).unwrap();
    write(dir.path(), "Tool.app/Contents/Info.plist", "plist");
    write(dir.path(), ".cache/inside.txt", "c");
    write(dir.path(), "node_modules/x/index.js", "js");

    let result = scan(dir.path(), &empty_config(dir.path())).unwrap();

    let root = real_path(dir.path());
    assert_eq!(result.folders, [root.join("Empty"), root.join("Work")]);
}

#[test]
fn lists_the_topmost_empty_folders_and_never_one_holding_a_hidden_or_protected_item() {
    let dir = scan_root();
    write(dir.path(), "Empty/.DS_Store", "ds");
    fs::create_dir_all(dir.path().join("Empty/inside/deeper")).unwrap();
    write(dir.path(), "Work/report.pdf", "pdf");
    fs::create_dir_all(dir.path().join("Work/blank")).unwrap();
    write(dir.path(), "Secret/.env", "key");
    fs::create_dir_all(dir.path().join("Code/node_modules")).unwrap();

    let result = scan(dir.path(), &empty_config(dir.path())).unwrap();

    let root = real_path(dir.path());
    assert_eq!(
        result.empty_folders,
        [root.join("Empty"), root.join("Work/blank")]
    );
}

/// Scrivener isn't installed, so only the app's own list says `.scriv` is one.
#[test]
fn a_folder_with_a_known_package_extension_is_a_package_though_the_os_doesnt_say_so() {
    let dir = scan_root();
    write(dir.path(), "Novel.scriv/Files/draft.rtf", "draft");

    let result = scan(dir.path(), &empty_config(dir.path())).unwrap();

    assert_eq!(relative_paths(&result, dir.path()), ["Novel.scriv"]);
    assert!(result.entries[0].is_package);
}

/// `.scptd` isn't on the app's list: only macOS says it is a Package.
#[test]
#[cfg(target_os = "macos")]
fn a_folder_macos_calls_a_package_is_one_though_the_app_doesnt_list_it() {
    let dir = scan_root();
    write(
        dir.path(),
        "Tool.scptd/Contents/Resources/main.scpt",
        "script",
    );

    let result = scan(dir.path(), &empty_config(dir.path())).unwrap();

    assert_eq!(relative_paths(&result, dir.path()), ["Tool.scptd"]);
    assert!(result.entries[0].is_package);
}

#[test]
fn treats_packages_as_one_item_with_their_total_size() {
    let dir = scan_root();
    write(dir.path(), "Tool.app/Contents/MacOS/tool", "0123456789");
    write(dir.path(), "Tool.app/Contents/Info.plist", "plist");
    write(dir.path(), "Tool.app/Contents/.hidden", "abc");
    symlink(dir.path(), dir.path().join("Tool.app/Contents/bin"));
    write(dir.path(), "school/Essay.pages/Index.zip", "1234");
    write(dir.path(), "school/plain.txt", "p");

    let result = scan(dir.path(), &empty_config(dir.path())).unwrap();

    assert_eq!(
        relative_paths(&result, dir.path()),
        ["Tool.app", "school/Essay.pages", "school/plain.txt"]
    );
    let app = result
        .entries
        .iter()
        .find(|e| e.name == "Tool.app")
        .unwrap();
    assert!(app.is_package);
    assert_eq!(app.extension, "app");
    assert_eq!(app.size, 18);
    let essay = result
        .entries
        .iter()
        .find(|e| e.name == "Essay.pages")
        .unwrap();
    assert!(essay.is_package);
    assert_eq!(essay.size, 4);
}

#[test]
#[cfg(unix)]
fn an_unreadable_folder_is_counted_and_the_scan_carries_on() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scan_root();
    write(dir.path(), "fine.txt", "f");
    write(dir.path(), "locked/inside.txt", "i");
    let locked = dir.path().join("locked");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read_dir(&locked).is_ok() {
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        return; // Running as root, which permissions don't stop.
    }

    let result = scan(dir.path(), &empty_config(dir.path()));
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    let result = result.unwrap();

    assert_eq!(relative_paths(&result, dir.path()), ["fine.txt"]);
    assert_eq!(result.unreadable, [fs::canonicalize(&locked).unwrap()]);
    assert_eq!(result.root, fs::canonicalize(dir.path()).unwrap());
}

#[test]
#[cfg(unix)]
fn a_package_with_an_unreadable_folder_inside_is_still_listed() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scan_root();
    write(dir.path(), "Tool.app/Contents/Info.plist", "plist");
    write(dir.path(), "Tool.app/Contents/Locked/secret", "secret");
    let locked = dir.path().join("Tool.app/Contents/Locked");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read_dir(&locked).is_ok() {
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        return; // Running as root, which permissions don't stop.
    }

    let result = scan(dir.path(), &empty_config(dir.path()));
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    let result = result.unwrap();

    assert_eq!(relative_paths(&result, dir.path()), ["Tool.app"]);
    assert_eq!(result.entries[0].size, 5, "counts what it can read");
}

#[test]
#[cfg(unix)]
fn an_unreadable_entry_is_listed_and_the_scan_goes_on() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scan_root();
    write(dir.path(), "fine.txt", "f");
    write(dir.path(), "dim/hidden-details.txt", "h");
    write(dir.path(), "later/also-fine.txt", "a");
    // Its names can be listed, but nothing about them read.
    let dim = dir.path().join("dim");
    fs::set_permissions(&dim, fs::Permissions::from_mode(0o444)).unwrap();
    if fs::metadata(dim.join("hidden-details.txt")).is_ok() {
        fs::set_permissions(&dim, fs::Permissions::from_mode(0o755)).unwrap();
        return; // Running as root, which permissions don't stop.
    }

    let result = scan(dir.path(), &empty_config(dir.path()));
    fs::set_permissions(&dim, fs::Permissions::from_mode(0o755)).unwrap();
    let result = result.unwrap();

    assert_eq!(
        relative_paths(&result, dir.path()),
        ["fine.txt", "later/also-fine.txt"]
    );
    assert_eq!(
        result.unreadable,
        [real_path(dir.path()).join("dim/hidden-details.txt")]
    );
}
