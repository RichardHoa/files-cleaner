//! Each journey goes through the commands by name, with the arguments the UI
//! sends, then checks the files on disk. No window is opened: the commands are
//! where the UI and the core meet.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use files_cleaner_core::OsTrash;
use files_cleaner_lib::{start, with_commands, Host, Model};
use serde_json::{json, Value};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{get_ipc_response, mock_builder, mock_context, noop_assets, MockRuntime};
use tauri::webview::InvokeRequest;
use tauri::{App, WebviewWindow, WebviewWindowBuilder};
use tempfile::TempDir;

/// Progress goes nowhere: the mock runtime has no page to run its callback.
const CHANNEL: &str = "__CHANNEL__:1";

/// Renames into a folder of its own, so it never touches the real Trash.
struct FakeTrash {
    folder: PathBuf,
    landed: Mutex<usize>,
}

impl OsTrash for FakeTrash {
    fn blocked(&self, _: &Path) -> Option<String> {
        None
    }

    fn trash(&self, path: &Path) -> Result<PathBuf, String> {
        fs::create_dir_all(&self.folder).map_err(|e| e.to_string())?;
        let mut count = self.landed.lock().unwrap();
        *count += 1;
        let name = path.file_name().unwrap().to_string_lossy();
        let landed = self.folder.join(format!("{count} {name}"));
        fs::rename(path, &landed).map_err(|e| e.to_string())?;
        Ok(landed)
    }

    fn put_back(&self, landed: &Path, to: &Path) -> Result<(), String> {
        if to.exists() {
            return Err(format!("{} already exists", to.display()));
        }
        fs::rename(landed, to).map_err(|e| e.to_string())
    }
}

/// Never fetched: the journeys don't download, and no file means not installed.
fn models_never_downloaded() -> [Model; 2] {
    let model = |name: &str| Model {
        role: format!("{name} model"),
        name: name.to_string(),
        file_name: format!("{name}.gguf"),
        url: format!("http://127.0.0.1:9/{name}.gguf"),
        size: 1,
        sha256: String::new(),
    };
    [model("reading"), model("comparison")]
}

struct TestApp {
    // Declared first, so it's dropped before the app it holds on to.
    webview: WebviewWindow<MockRuntime>,
    _app: App<MockRuntime>,
    folder: TempDir,
}

impl TestApp {
    /// Not the system temp folder: it's a Protected Path, which would hide the
    /// test's files from the scan.
    fn new() -> Self {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-tmp");
        fs::create_dir_all(&base).unwrap();
        let folder = tempfile::Builder::new()
            .prefix("e2e-")
            .tempdir_in(base)
            .unwrap();
        let trash = FakeTrash {
            folder: folder.path().join("trash"),
            landed: Mutex::new(0),
        };
        let host = Host::new(
            folder.path().join("data"),
            folder.path().join("home"),
            Arc::new(trash),
        );
        let app = with_commands(mock_builder())
            .build(mock_context(noop_assets()))
            .unwrap();
        start(app.handle(), host, models_never_downloaded());
        let webview = WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        fs::create_dir_all(folder.path().join("files")).unwrap();
        TestApp {
            webview,
            _app: app,
            folder,
        }
    }

    fn invoke(&self, command: &str, args: Value) -> Result<Value, Value> {
        let request = InvokeRequest {
            cmd: command.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: if cfg!(windows) {
                "http://tauri.localhost"
            } else {
                "tauri://localhost"
            }
            .parse()
            .unwrap(),
            body: InvokeBody::Json(args),
            headers: Default::default(),
            invoke_key: tauri::test::INVOKE_KEY.to_string(),
        };
        get_ipc_response(&self.webview, request).map(|body| body.deserialize::<Value>().unwrap())
    }

    fn ok(&self, command: &str, args: Value) -> Value {
        self.invoke(command, args)
            .unwrap_or_else(|e| panic!("{command} failed: {e}"))
    }

    fn error(&self, command: &str, args: Value) -> String {
        match self.invoke(command, args) {
            Ok(value) => panic!("{command} should have failed, but gave {value}"),
            Err(e) => e["message"].as_str().unwrap_or_default().to_string(),
        }
    }

    fn files(&self) -> PathBuf {
        self.folder.path().join("files")
    }

    fn settings(&self) -> PathBuf {
        self.folder.path().join("data").join("settings.json")
    }

    fn write(&self, relative: &str, contents: &str) -> PathBuf {
        let path = self.files().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, contents).unwrap();
        path
    }
}

#[test]
fn a_changed_setting_is_saved_an_invalid_one_leaves_the_file_alone_and_reset_brings_back_the_defaults(
) {
    let app = TestApp::new();
    let loaded = app.ok("load_config", json!({}));
    assert_eq!(loaded["config"]["defaultCopyRule"], "newest");
    assert_eq!(loaded["path"], json!(app.settings()));

    let changed = app.ok(
        "change_setting",
        json!({ "change": { "key": "defaultCopyRule", "value": "oldest" } }),
    );
    assert_eq!(changed["config"]["defaultCopyRule"], "oldest");
    assert_eq!(
        app.ok("load_config", json!({}))["config"]["defaultCopyRule"],
        "oldest"
    );

    let saved = fs::read(app.settings()).unwrap();
    let refused = app.error(
        "change_setting",
        json!({ "change": { "key": "smallestFolder", "value": 50 } }),
    );
    assert!(refused.contains("2 and 10"), "{refused}");
    assert_eq!(fs::read(app.settings()).unwrap(), saved);

    let reset = app.ok("reset_settings", json!({}));
    assert_eq!(reset["config"]["defaultCopyRule"], "newest");
}

#[test]
fn the_describing_model_cant_be_picked_as_an_ordinary_setting() {
    let app = TestApp::new();
    let refused = app.error(
        "change_setting",
        json!({ "change": { "key": "describingModel", "value": "https://huggingface.co/a/b/resolve/main/c.gguf" } }),
    );
    assert!(refused.contains("Advanced"), "{refused}");
    assert!(!app.settings().exists());
}

fn ids(plan: &Value) -> Vec<Value> {
    plan["operations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|op| op["id"].clone())
        .collect()
}

impl TestApp {
    /// The Scan Root as the scan names it, which later commands are keyed by.
    fn scan(&self) -> Value {
        let scanned = self.ok(
            "scan",
            json!({ "scanRoot": self.files(), "scanId": 1, "onProgress": CHANNEL }),
        );
        scanned["root"].clone()
    }

    fn papers_rule(&self) {
        self.ok(
            "change_setting",
            json!({ "change": { "key": "rules", "value": [
                { "match": { "extensions": ["pdf"] }, "groupBy": { "type": "folder", "name": "Papers" } }
            ] } }),
        );
    }

    /// Every file of each Rule's folder goes into it, made where it's proposed.
    fn plan_rule_folders(&self, root: &Value) -> Value {
        let grouping = self.ok("rule_folders", json!({ "scanRoot": root }));
        let folders: Vec<Value> = grouping["folders"]
            .as_array()
            .unwrap()
            .iter()
            .map(|folder| {
                let files: Vec<Value> = folder["files"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|file| json!([file, "inFolder"]))
                    .collect();
                json!({ "name": folder["name"], "choice": { "type": "createHere" }, "files": files })
            })
            .collect();
        self.ok(
            "build_review_plan",
            json!({ "scanRoot": root, "duplicates": [], "folders": folders }),
        )
    }

    fn run(&self, root: &Value, plan: &Value, run_id: u64) -> Value {
        self.ok(
            "run_plan",
            json!({ "scanRoot": root, "approved": ids(plan), "runId": run_id, "onProgress": CHANNEL }),
        )
    }

    fn sessions(&self) -> Value {
        self.ok("list_sessions", json!({ "offset": 0, "limit": 10 }))
    }
}

#[test]
fn a_rule_plan_runs_moves_its_files_and_can_be_undone_and_redone() {
    let app = TestApp::new();
    app.write("a.pdf", "first paper");
    app.write("b.pdf", "second paper");
    app.write("notes.txt", "not a paper");
    app.papers_rule();
    let root = app.scan();

    let plan = app.plan_rule_folders(&root);
    let summary = app.run(&root, &plan, 1);

    let papers = app.files().join("Papers");
    assert!(papers.join("a.pdf").is_file());
    assert!(papers.join("b.pdf").is_file());
    assert!(!app.files().join("a.pdf").exists());
    assert!(app.files().join("notes.txt").is_file());
    let session_id = summary["sessionId"].clone();
    let listed = app.sessions();
    assert_eq!(listed["total"], 1);
    assert_eq!(listed["sessions"][0]["id"], session_id);
    let details = app.ok("session_details", json!({ "sessionId": session_id }));
    let operations = details["operations"].as_array().unwrap();
    assert_eq!(operations.len(), 3, "one folder made and two files moved");

    app.ok(
        "undo",
        json!({ "sessionId": session_id, "operationIds": null, "onProgress": CHANNEL }),
    );
    assert!(app.files().join("a.pdf").is_file());
    assert!(app.files().join("b.pdf").is_file());
    assert!(!papers.exists());

    let all: Vec<Value> = operations.iter().map(|op| op["id"].clone()).collect();
    app.ok(
        "redo_operations",
        json!({ "sessionId": session_id, "operationIds": all, "onProgress": CHANNEL }),
    );
    assert!(papers.join("a.pdf").is_file());
    assert!(papers.join("b.pdf").is_file());
}

#[test]
fn a_duplicate_goes_to_the_trash_and_undo_brings_it_back() {
    let app = TestApp::new();
    let kept = app.write("report.txt", "the same words");
    let copy = app.write("old/report copy.txt", "the same words");
    let root = app.scan();

    let groups = app.ok(
        "find_duplicates",
        json!({ "scanRoot": root, "onProgress": CHANNEL }),
    );
    let copies: Vec<Value> = groups[0]["copies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|copy| copy["path"].clone())
        .collect();
    assert_eq!(copies.len(), 2);
    let trashed = copies
        .iter()
        .find(|path| path.as_str().unwrap().ends_with("report copy.txt"))
        .unwrap();
    let plan = app.ok(
        "build_review_plan",
        json!({
            "scanRoot": root,
            "duplicates": [{ "kept": copies.iter().find(|p| *p != trashed), "trash": [trashed] }],
            "folders": [],
        }),
    );
    let summary = app.run(&root, &plan, 1);

    assert!(kept.is_file());
    assert!(!copy.exists());
    let in_trash = fs::read_dir(app.folder.path().join("trash"))
        .unwrap()
        .count();
    assert!(in_trash >= 1);

    app.ok(
        "undo",
        json!({ "sessionId": summary["sessionId"], "operationIds": null, "onProgress": CHANNEL }),
    );
    assert_eq!(fs::read_to_string(&copy).unwrap(), "the same words");
}

#[test]
fn nothing_runs_or_groups_before_a_scan_and_a_plan() {
    let app = TestApp::new();
    app.write("a.pdf", "paper");

    let unscanned = app.error("rule_folders", json!({ "scanRoot": app.files() }));
    assert!(unscanned.contains("Scan a folder first"), "{unscanned}");

    let root = app.scan();
    let unplanned = app.error(
        "run_plan",
        json!({ "scanRoot": root, "approved": [], "runId": 1, "onProgress": CHANNEL }),
    );
    assert!(unplanned.contains("Build a Plan first"), "{unplanned}");
}

#[test]
fn a_run_while_its_scan_root_is_busy_is_refused_and_its_plan_is_kept_for_a_retry() {
    let app = TestApp::new();
    app.write("a.pdf", "paper");
    app.papers_rule();
    let root = app.scan();
    let plan = app.plan_rule_folders(&root);

    let journal = app.folder.path().join("data").join("sessions");
    let busy =
        files_cleaner_core::lock_scan_root(&journal, Path::new(root.as_str().unwrap())).unwrap();
    let refused = app.invoke(
        "run_plan",
        json!({ "scanRoot": root, "approved": ids(&plan), "runId": 1, "onProgress": CHANNEL }),
    );
    assert!(refused.is_err(), "{refused:?}");
    assert!(app.files().join("a.pdf").is_file());

    drop(busy);
    app.run(&root, &plan, 2);
    assert!(app.files().join("Papers").join("a.pdf").is_file());
}

#[test]
fn a_run_stopped_before_it_starts_puts_everything_back() {
    let app = TestApp::new();
    app.write("a.pdf", "paper");
    app.papers_rule();
    let root = app.scan();
    let plan = app.plan_rule_folders(&root);

    // The UI's Cancel can reach the app before its Run has started.
    assert_eq!(app.ok("cancel_run", json!({ "runId": 7 })), true);
    let summary = app.run(&root, &plan, 7);

    assert_eq!(summary["cancelled"], true);
    assert!(app.files().join("a.pdf").is_file());
    assert!(!app.files().join("Papers").exists());
}

#[test]
fn the_empty_folders_plan_trashes_a_folder_still_empty_and_keeps_one_refilled_since_the_scan() {
    let app = TestApp::new();
    fs::create_dir_all(app.files().join("empty")).unwrap();
    fs::create_dir_all(app.files().join("refilled")).unwrap();
    app.write("keep.txt", "keep");
    let root = app.scan();
    app.write("refilled/new.txt", "arrived after the scan");

    let base = Path::new(root.as_str().unwrap());
    let plan = app.ok(
        "build_emptied_folders_plan",
        json!({ "scanRoot": root, "folders": [base.join("empty"), base.join("refilled")] }),
    );
    app.run(&root, &plan, 1);

    assert!(!app.files().join("empty").exists());
    assert!(app.files().join("refilled").join("new.txt").is_file());
}

#[test]
fn scanned_folders_are_remembered_and_forgetting_all_files_clears_them_and_the_history() {
    let app = TestApp::new();
    app.write("a.pdf", "paper");
    app.papers_rule();
    let root = app.scan();
    let plan = app.plan_rule_folders(&root);
    app.run(&root, &plan, 1);

    let recent = app.ok("recent_scan_roots", json!({}));
    assert_eq!(recent.as_array().unwrap().len(), 1);
    assert_eq!(app.sessions()["total"], 1);

    app.ok("forget_all_files", json!({}));

    assert_eq!(app.ok("recent_scan_roots", json!({})), json!([]));
    assert_eq!(app.sessions()["total"], 0);
    assert!(
        app.files().join("Papers").join("a.pdf").is_file(),
        "forgetting touches no file"
    );
}

#[test]
fn a_recent_scan_root_can_be_removed_and_every_session_deleted() {
    let app = TestApp::new();
    app.write("a.pdf", "paper");
    app.papers_rule();
    let root = app.scan();
    let plan = app.plan_rule_folders(&root);
    app.run(&root, &plan, 1);

    app.ok(
        "remove_recent_scan_root",
        json!({ "scanRoot": app.files() }),
    );
    assert_eq!(app.ok("recent_scan_roots", json!({})), json!([]));

    assert_eq!(app.ok("delete_all_sessions", json!({})), 1);
    assert_eq!(app.sessions()["total"], 0);
}
