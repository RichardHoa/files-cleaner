//! Thin on purpose: the logic lives in the core library (ADR-0003).

use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

mod downloads;
mod menu;
mod models;

use files_cleaner_core::{
    self as core, Config, DuplicateChoice, DuplicateGroup, DuplicateProgress, OsTrash, Plan,
    RecentScanRoot, RunProgress, ScanProgress, ScanResult, SessionDetails, SessionPage,
    SettingChange, SuggestedFolderChoice, Summary, SystemTrash,
};
use files_cleaner_grouping::{self as grouping, CardStore, Grouping, LlamaModels};
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, Manager, Runtime, State};
use tauri_plugin_opener::OpenerExt;

use models::GroupingModels;
pub use models::Model;

const SETTINGS_FILE_NAME: &str = "settings.json";
const SESSIONS_FOLDER_NAME: &str = "sessions";
const MODELS_FOLDER_NAME: &str = "grouping-models";
const CARDS_FOLDER_NAME: &str = "grouping-cards";
#[cfg(target_os = "macos")]
const PDFIUM_LIBRARY: &str = "pdfium/libpdfium.dylib";
#[cfg(target_os = "windows")]
const PDFIUM_LIBRARY: &str = "pdfium/pdfium.dll";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const PDFIUM_LIBRARY: &str = "pdfium/libpdfium.so";
const TESSDATA_FOLDER: &str = "tessdata";

/// Each open Scan's, by Scan Root, kept here so the UI doesn't send them back.
/// One lock holds them all, so neither outlives its scan.
#[derive(Default)]
struct Scans(Mutex<HashMap<PathBuf, Scanned>>);

struct Scanned {
    scan: Arc<ScanResult>,
    duplicates: Option<Arc<Vec<DuplicateGroup>>>,
    plan: Option<Plan>,
}

/// Cancelling covers both the scan and the search for duplicates after it.
#[derive(Default)]
struct Scanning(Mutex<ScanFlag>);

#[derive(Default)]
struct ScanFlag {
    id: u64,
    cancel: Arc<AtomicBool>,
    /// A Cancel can reach the app before its scan has started; that scan then
    /// starts cancelled.
    cancelled: u64,
}

/// By Run ID, as Scans run Sessions side by side. Like `Scanning`, a Cancel
/// can reach the app before its Run has started.
#[derive(Default)]
struct Running(Mutex<HashMap<u64, Arc<AtomicBool>>>);

/// By Scan Root, so stopping one Scan's reading leaves the others'.
#[derive(Default)]
struct Analysing(Mutex<HashMap<PathBuf, Arc<AtomicBool>>>);

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CommandError {
    message: String,
    config_path: Option<PathBuf>,
    line: Option<usize>,
    column: Option<usize>,
}

impl CommandError {
    fn new(message: impl ToString) -> Self {
        CommandError {
            message: message.to_string(),
            config_path: None,
            line: None,
            column: None,
        }
    }
}

async fn blocking<T, E>(
    work: impl FnOnce() -> Result<T, E> + Send + 'static,
) -> Result<T, CommandError>
where
    T: Send + 'static,
    E: ToString + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(CommandError::new)?
        .map_err(CommandError::new)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LoadedConfig {
    path: PathBuf,
    config: Config,
}

/// What the app keeps its data in and trashes through. Managed state, so tests
/// can give it a temp folder and a fake Trash instead of the user's own.
#[derive(Clone)]
pub struct Host {
    data: PathBuf,
    home: PathBuf,
    trash: Arc<dyn OsTrash + Send + Sync>,
}

impl Host {
    pub fn new(data: PathBuf, home: PathBuf, trash: Arc<dyn OsTrash + Send + Sync>) -> Self {
        Host { data, home, trash }
    }

    fn system<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Self> {
        Ok(Host::new(
            app.path().app_data_dir()?,
            app.path().home_dir()?,
            Arc::new(SystemTrash),
        ))
    }

    fn path(&self, name: &str) -> PathBuf {
        self.data.join(name)
    }

    fn settings(&self) -> PathBuf {
        self.path(SETTINGS_FILE_NAME)
    }

    fn journal_dir(&self) -> PathBuf {
        self.path(SESSIONS_FOLDER_NAME)
    }
}

/// Read afresh, so every command sees the latest saved settings.
fn read_config(host: &Host) -> Result<LoadedConfig, CommandError> {
    let path = host.settings();
    match core::read_config(&path, &host.home) {
        Ok(config) => Ok(LoadedConfig { path, config }),
        Err(e) => Err(CommandError {
            message: e.message,
            config_path: Some(path),
            line: e.line,
            column: e.column,
        }),
    }
}

#[tauri::command]
fn load_config(host: State<'_, Host>) -> Result<LoadedConfig, CommandError> {
    read_config(&host)
}

#[tauri::command]
fn reset_settings(host: State<'_, Host>) -> Result<LoadedConfig, CommandError> {
    let path = host.settings();
    let config = core::reset_config(&path, &host.home).map_err(|e| CommandError::new(e.message))?;
    Ok(LoadedConfig { path, config })
}

#[tauri::command]
fn change_setting(
    host: State<'_, Host>,
    change: SettingChange,
) -> Result<LoadedConfig, CommandError> {
    // The describing model is switched only once it has passed its check.
    if matches!(change, SettingChange::DescribingModel(_)) {
        return Err(CommandError::new(
            "Pick the describing model under Advanced in Settings.",
        ));
    }
    save_setting(&host, &change)
}

fn save_setting(host: &Host, change: &SettingChange) -> Result<LoadedConfig, CommandError> {
    let path = host.settings();
    let config =
        core::save_config(&path, change, &host.home).map_err(|e| CommandError::new(e.message))?;
    Ok(LoadedConfig { path, config })
}

/// A warning only: any folder can still be scanned.
#[tauri::command]
fn scan_root_warning(
    host: State<'_, Host>,
    scan_root: PathBuf,
) -> Result<Option<String>, CommandError> {
    let loaded = read_config(&host)?;
    Ok(core::scan_root_warning(&scan_root, &loaded.config))
}

/// Called only once any protected-path warning is accepted, so this is where
/// the folder becomes a Recent Scan Root.
#[tauri::command]
async fn scan(
    host: State<'_, Host>,
    scans: State<'_, Scans>,
    scanning: State<'_, Scanning>,
    scan_root: PathBuf,
    scan_id: u64,
    on_progress: Channel<ScanProgress>,
) -> Result<ScanResult, CommandError> {
    let cancel = {
        let mut flag = scanning.0.lock().unwrap();
        flag.id = scan_id;
        flag.cancel = Arc::new(AtomicBool::new(flag.cancelled == scan_id));
        Arc::clone(&flag.cancel)
    };
    let loaded = read_config(&host)?;
    // A list that can't be saved only loses the shortcut; the scan goes on.
    if let Err(e) = core::record_recent_scan_root(&host.settings(), &scan_root) {
        eprintln!("Couldn't save the Recent Scan Roots: {e}");
    }
    let journal_dir = host.journal_dir();
    let walked = scan_root.clone();
    let result = blocking(move || {
        // Makes it busy, so nothing is undone into it while it's scanned (ADR-0015).
        let _busy = core::lock_scan_root(&journal_dir, &walked).map_err(|e| e.to_string())?;
        // A closed window can't receive progress; the scan carries on.
        core::scan_with_progress(&walked, &loaded.config, &cancel, |progress| {
            let _ = on_progress.send(progress);
        })
        .map_err(|e| e.to_string())
    })
    .await?;
    // Scanning a Scan Root again replaces its Scan.
    scans.0.lock().unwrap().insert(
        scan_root,
        Scanned {
            scan: Arc::new(result.clone()),
            duplicates: None,
            plan: None,
        },
    );
    Ok(result)
}

/// Kept, so reading leaves out the copies to trash.
#[tauri::command]
async fn find_duplicates(
    host: State<'_, Host>,
    scans: State<'_, Scans>,
    scanning: State<'_, Scanning>,
    scan_root: PathBuf,
    on_progress: Channel<DuplicateProgress>,
) -> Result<Vec<DuplicateGroup>, CommandError> {
    // The scan's flag: a Cancel that came in since the scan ended stops this too.
    let cancel = Arc::clone(&scanning.0.lock().unwrap().cancel);
    let rule = read_config(&host)?.config.default_copy_rule;
    let scan = open_scan(&scans, &scan_root)?;
    let searched = Arc::clone(&scan);
    let groups = blocking(move || {
        // A closed window can't receive progress; the search carries on.
        core::duplicate_groups(&searched, rule, &cancel, |progress| {
            let _ = on_progress.send(progress);
        })
        .ok_or("The search for duplicates was cancelled")
    })
    .await?;
    // Kept only if no newer scan came in while searching.
    if let Some(scanned) = scans
        .0
        .lock()
        .unwrap()
        .get_mut(&scan_root)
        .filter(|s| Arc::ptr_eq(&s.scan, &scan))
    {
        scanned.duplicates = Some(Arc::new(groups.clone()));
    }
    Ok(groups)
}

#[tauri::command]
fn cancel_scan(scanning: State<'_, Scanning>, scan_id: u64) {
    let mut flag = scanning.0.lock().unwrap();
    flag.cancelled = scan_id;
    if flag.id == scan_id {
        flag.cancel.store(true, Ordering::Relaxed);
    }
}

/// The Plan is kept, so a run refused as Busy can be retried.
#[tauri::command]
async fn run_plan(
    host: State<'_, Host>,
    scans: State<'_, Scans>,
    running: State<'_, Running>,
    scan_root: PathBuf,
    approved: Vec<String>,
    run_id: u64,
    on_progress: Channel<RunProgress>,
) -> Result<Summary, CommandError> {
    let cancel = Arc::clone(running.0.lock().unwrap().entry(run_id).or_default());
    let journal_dir = host.journal_dir();
    let trash = Arc::clone(&host.trash);
    let plan = scans
        .0
        .lock()
        .unwrap()
        .get(&scan_root)
        .and_then(|s| s.plan.clone());
    let plan = plan.ok_or_else(|| CommandError::new("Build a Plan first"))?;
    let stopped = Arc::clone(&cancel);
    let summary = blocking(move || {
        // A closed window can't receive progress; the Run carries on.
        core::run_with_progress(
            &plan,
            &approved,
            &journal_dir,
            &*trash,
            &stopped,
            |progress| {
                let _ = on_progress.send(progress);
            },
        )
    })
    .await;
    // Set, so a Cancel that comes in later says it was too late.
    cancel.store(true, Ordering::Relaxed);
    summary
}

/// The Operation under way finishes, then everything the Run did is put back.
/// False once the Run has finished, as nothing will be put back.
#[tauri::command]
fn cancel_run(running: State<'_, Running>, run_id: u64) -> bool {
    let mut runs = running.0.lock().unwrap();
    !runs
        .entry(run_id)
        .or_default()
        .swap(true, Ordering::Relaxed)
}

/// Progress is reported the way a Run reports it. There is no Cancel.
#[tauri::command]
async fn undo(
    host: State<'_, Host>,
    session_id: String,
    operation_ids: Option<Vec<String>>,
    on_progress: Channel<RunProgress>,
) -> Result<Summary, CommandError> {
    let journal_dir = host.journal_dir();
    let trash = Arc::clone(&host.trash);
    blocking(move || {
        core::undo_with_progress(
            &session_id,
            operation_ids.as_deref(),
            &journal_dir,
            &*trash,
            |progress| {
                let _ = on_progress.send(progress);
            },
        )
    })
    .await
}

#[tauri::command]
async fn redo_operations(
    host: State<'_, Host>,
    session_id: String,
    operation_ids: Vec<String>,
    on_progress: Channel<RunProgress>,
) -> Result<Summary, CommandError> {
    let journal_dir = host.journal_dir();
    let trash = Arc::clone(&host.trash);
    blocking(move || {
        core::redo_with_progress(
            &session_id,
            &operation_ids,
            &journal_dir,
            &*trash,
            |progress| {
                let _ = on_progress.send(progress);
            },
        )
    })
    .await
}

#[tauri::command]
async fn retry_operations(
    host: State<'_, Host>,
    session_id: String,
    operation_ids: Vec<String>,
    on_progress: Channel<RunProgress>,
) -> Result<Summary, CommandError> {
    let journal_dir = host.journal_dir();
    let trash = Arc::clone(&host.trash);
    blocking(move || {
        core::retry_with_progress(
            &session_id,
            &operation_ids,
            &journal_dir,
            &*trash,
            |progress| {
                let _ = on_progress.send(progress);
            },
        )
    })
    .await
}

#[tauri::command]
fn session_details(
    host: State<'_, Host>,
    session_id: String,
) -> Result<SessionDetails, CommandError> {
    core::session_details(&session_id, &host.journal_dir()).map_err(CommandError::new)
}

#[tauri::command]
fn list_sessions(
    host: State<'_, Host>,
    offset: usize,
    limit: usize,
) -> Result<SessionPage, CommandError> {
    core::list_sessions(&host.journal_dir(), offset, limit).map_err(CommandError::new)
}

#[tauri::command]
fn delete_all_sessions(host: State<'_, Host>) -> Result<usize, CommandError> {
    core::delete_all_sessions(&host.journal_dir()).map_err(CommandError::new)
}

/// The config, Rules, onboarding and Grouping Models stay.
#[tauri::command]
fn forget_all_files(host: State<'_, Host>) -> Result<(), CommandError> {
    let cards = host.path(CARDS_FOLDER_NAME);
    let records = core::FileRecords {
        journal_dir: &host.journal_dir(),
        settings: &host.settings(),
    };
    core::forget_all_files(&records, || clear_cards(cards)).map_err(CommandError::new)
}

#[tauri::command]
fn recent_scan_roots(host: State<'_, Host>) -> Result<Vec<RecentScanRoot>, CommandError> {
    Ok(core::recent_scan_roots(&host.settings()))
}

#[tauri::command]
fn remove_recent_scan_root(host: State<'_, Host>, scan_root: PathBuf) -> Result<(), CommandError> {
    core::remove_recent_scan_root(&host.settings(), &scan_root).map_err(CommandError::new)
}

fn open_scan(scans: &Scans, scan_root: &Path) -> Result<Arc<ScanResult>, CommandError> {
    let scan = scans
        .0
        .lock()
        .unwrap()
        .get(scan_root)
        .map(|s| Arc::clone(&s.scan));
    scan.ok_or_else(|| CommandError::new("Scan a folder first"))
}

/// Its scan, duplicates and Plan are dropped once the UI is done with them.
#[tauri::command]
fn end_scan(scans: State<'_, Scans>, scan_root: PathBuf) {
    scans.0.lock().unwrap().remove(&scan_root);
}

fn without_copies(scans: &Scans, scan_root: &Path) -> Result<ScanResult, CommandError> {
    let (scan, duplicates) = {
        let guard = scans.0.lock().unwrap();
        let scanned = guard
            .get(scan_root)
            .ok_or_else(|| CommandError::new("Scan a folder first"))?;
        (Arc::clone(&scanned.scan), scanned.duplicates.clone())
    };
    let copies: HashSet<&Path> = duplicates
        .iter()
        .flat_map(|groups| groups.iter())
        .flat_map(|group| group.copies.iter().skip(1))
        .map(|copy| copy.path.as_path())
        .collect();
    Ok(ScanResult {
        entries: scan
            .entries
            .iter()
            .filter(|entry| !copies.contains(entry.path.as_path()))
            .cloned()
            .collect(),
        ..(*scan).clone()
    })
}

/// Optional: without PDFium or OCR's files, PDFs are read by name.
fn bundled<R: Runtime>(app: &AppHandle<R>, path: &str) -> Option<PathBuf> {
    let path = app.path().resource_dir().ok()?.join(path);
    path.exists().then_some(path)
}

/// CI runs it on each installer it builds, to catch missing bundled files.
const SELF_CHECK_FLAG: &str = "--self-check";

const SELF_CHECK_PDF: &[u8] = b"%PDF-1.4
1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj
2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj
3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 100]/Resources<</Font<</F1 4 0 R>>>>/Contents 5 0 R>>endobj
4 0 obj<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>endobj
5 0 obj<</Length 73>>stream
BT /F1 18 Tf 20 40 Td (Files Cleaner checks that PDFium reads this) Tj ET
endstream endobj
trailer<</Root 1 0 R>>
%%EOF
";

/// Goes through the same child process an analysis uses, so it tests the real
/// path.
fn self_check(app: &AppHandle) -> Result<(), String> {
    let pdfium = bundled(app, PDFIUM_LIBRARY)
        .ok_or_else(|| format!("{PDFIUM_LIBRARY} isn't in the app's resources"))?;
    let tessdata = bundled(app, TESSDATA_FOLDER)
        .ok_or_else(|| format!("{TESSDATA_FOLDER} isn't in the app's resources"))?;
    let languages = fs::read_dir(&tessdata)
        .map_err(|e| format!("{}: {e}", tessdata.display()))?
        .flatten()
        .filter(|entry| {
            entry
                .path()
                .extension()
                .is_some_and(|ext| ext == "traineddata")
        })
        .count();
    if languages == 0 {
        return Err(format!("{} has no language files", tessdata.display()));
    }
    let pdf = std::env::temp_dir().join("files-cleaner-self-check.pdf");
    fs::write(&pdf, SELF_CHECK_PDF).map_err(|e| format!("{}: {e}", pdf.display()))?;
    let content = grouping::read(&pdf, "self-check.pdf", Some(&pdfium), Some(&tessdata));
    let _ = fs::remove_file(&pdf);
    if !content.body.contains("PDFium reads this") {
        return Err(format!(
            "PDFium at {} couldn't read a PDF",
            pdfium.display()
        ));
    }
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AnalysisResult {
    grouping: Grouping,
    /// `None` when every card was stored, so no model ran.
    device: Option<String>,
}

#[tauri::command]
fn rule_overlaps(rules: Vec<core::Rule>) -> Vec<Option<usize>> {
    grouping::rule_overlaps(&rules)
}

/// By code alone and so at once: shown while the rest are read.
#[tauri::command]
async fn rule_folders(
    host: State<'_, Host>,
    scans: State<'_, Scans>,
    models: State<'_, Arc<GroupingModels>>,
    scan_root: PathBuf,
) -> Result<Grouping, CommandError> {
    let rules = read_config(&host)?.config.rules;
    let scan = without_copies(&scans, &scan_root)?;
    // Their files wait for the models, if they're installed.
    let by_meaning = models.installed();
    // Finding the existing folders the Rules' folders match reads the disk.
    blocking(move || Ok::<_, Infallible>(grouping::group_by_rules(&scan, &rules, by_meaning))).await
}

/// Without `read`, it groups as if stopped before the first file. Copies
/// trashed by default are left out (ADR 0007).
#[tauri::command]
async fn analyse_loose_files<R: Runtime>(
    app: AppHandle<R>,
    scans: State<'_, Scans>,
    analysing: State<'_, Analysing>,
    models: State<'_, Arc<GroupingModels>>,
    scan_root: PathBuf,
    read: bool,
    on_progress: Channel<grouping::Progress>,
) -> Result<AnalysisResult, CommandError> {
    // Set first, so a Cancel that comes in while starting isn't lost.
    let cancel = Arc::new(AtomicBool::new(false));
    analysing
        .0
        .lock()
        .unwrap()
        .insert(scan_root.clone(), Arc::clone(&cancel));
    let stop = Arc::new(AtomicBool::new(!read));
    let host = app
        .try_state::<Host>()
        .ok_or_else(|| CommandError::new("The app hasn't started yet"))?;
    let config = read_config(&host)?.config;
    let settings = config.grouping;
    let rules = config.rules;
    let scan = without_copies(&scans, &scan_root)?;
    // Without the Grouping Models, only the Rules sort files.
    if !models.installed() {
        return Ok(AnalysisResult {
            grouping: grouping::group_by_rules(&scan, &rules, false),
            device: None,
        });
    }
    let (llm, embedding) = models
        .files(config.describing_model.as_deref())
        .map_err(CommandError::new)?;
    let store = CardStore::open(host.path(CARDS_FOLDER_NAME));
    let pdfium = bundled(&app, PDFIUM_LIBRARY);
    let tessdata = bundled(&app, TESSDATA_FOLDER);
    let analysis = blocking(move || {
        // Dropped when the analysis ends, freeing the models' memory.
        let mut models = LlamaModels::new(&llm, &embedding);
        let input = grouping::Input {
            scan: &scan,
            settings,
            store: &store,
            pdfium: pdfium.as_deref(),
            tessdata: tessdata.as_deref(),
            rules: &rules,
        };
        // A closed window can't receive progress; the analysis carries on.
        grouping::analyse(&input, &mut models, &cancel, &stop, |progress| {
            let _ = on_progress.send(progress);
        })
    })
    .await?;
    Ok(AnalysisResult {
        grouping: analysis.grouping,
        device: analysis.device,
    })
}

/// Hashes every file, so it can take a while; `cancel_analysis` stops it.
#[tauri::command]
async fn files_to_read(
    host: State<'_, Host>,
    scans: State<'_, Scans>,
    analysing: State<'_, Analysing>,
    models: State<'_, Arc<GroupingModels>>,
    scan_root: PathBuf,
) -> Result<usize, CommandError> {
    let cancel = Arc::new(AtomicBool::new(false));
    analysing
        .0
        .lock()
        .unwrap()
        .insert(scan_root.clone(), Arc::clone(&cancel));
    if !models.installed() {
        return Ok(0);
    }
    let config = read_config(&host)?.config;
    let (llm, embedding) = models
        .files(config.describing_model.as_deref())
        .map_err(CommandError::new)?;
    let scan = without_copies(&scans, &scan_root)?;
    let store = CardStore::open(host.path(CARDS_FOLDER_NAME));
    blocking(move || {
        // Never loaded: only their names are needed, to find the stored cards.
        let models = LlamaModels::new(&llm, &embedding);
        let input = grouping::Input {
            scan: &scan,
            settings: config.grouping,
            store: &store,
            pdfium: None,
            tessdata: None,
            rules: &config.rules,
        };
        grouping::files_to_read(&input, &models, &cancel)
    })
    .await
}

#[tauri::command]
fn cancel_analysis(analysing: State<'_, Analysing>, scan_root: PathBuf) {
    if let Some(cancel) = analysing.0.lock().unwrap().get(&scan_root) {
        cancel.store(true, Ordering::Relaxed);
    }
}

/// Traces of earlier analyses go too.
#[tauri::command]
fn clear_grouping_cards(host: State<'_, Host>) -> Result<(), CommandError> {
    clear_cards(host.path(CARDS_FOLDER_NAME)).map_err(CommandError::new)
}

fn clear_cards(folder: PathBuf) -> std::io::Result<()> {
    grouping::clear_trace();
    CardStore::open(folder).clear()
}

/// Kept for `run_plan`: each pane's approval is built just before it runs.
#[tauri::command]
async fn build_review_plan(
    host: State<'_, Host>,
    scans: State<'_, Scans>,
    scan_root: PathBuf,
    duplicates: Vec<DuplicateChoice>,
    folders: Vec<SuggestedFolderChoice>,
) -> Result<Plan, CommandError> {
    let scan = open_scan(&scans, &scan_root)?;
    let planned = Arc::clone(&scan);
    let trash = Arc::clone(&host.trash);
    // Finding names already taken, and emptied folders, reads the disk.
    let plan =
        blocking(move || core::build_review_plan(&planned, &*trash, &duplicates, &folders)).await?;
    keep_plan(&scans, &scan_root, &scan, &plan);
    Ok(plan)
}

/// Kept for `run_plan`, like a review Plan.
#[tauri::command]
async fn build_emptied_folders_plan(
    host: State<'_, Host>,
    scans: State<'_, Scans>,
    scan_root: PathBuf,
    folders: Vec<PathBuf>,
) -> Result<Plan, CommandError> {
    let scan = open_scan(&scans, &scan_root)?;
    let planned = Arc::clone(&scan);
    let trash = Arc::clone(&host.trash);
    // Whether each is still empty reads the disk.
    let plan = blocking(move || {
        Ok::<_, std::convert::Infallible>(core::build_emptied_folders_plan(
            &planned, &*trash, &folders,
        ))
    })
    .await?;
    keep_plan(&scans, &scan_root, &scan, &plan);
    Ok(plan)
}

/// Kept only if no newer scan came in while planning.
fn keep_plan(scans: &Scans, scan_root: &Path, scan: &Arc<ScanResult>, plan: &Plan) {
    if let Some(scanned) = scans
        .0
        .lock()
        .unwrap()
        .get_mut(scan_root)
        .filter(|s| Arc::ptr_eq(&s.scan, scan))
    {
        scanned.plan = Some(plan.clone());
    }
}

/// Only a file of its Scan, so the UI can't open just any path.
#[tauri::command]
fn open_file<R: Runtime>(
    app: AppHandle<R>,
    scans: State<'_, Scans>,
    scan_root: PathBuf,
    path: PathBuf,
) -> Result<(), CommandError> {
    if !open_scan(&scans, &scan_root)?
        .entries
        .iter()
        .any(|entry| entry.path == path)
    {
        return Err(CommandError::new("That file isn't part of this scan."));
    }
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(CommandError::new)
}

/// Only a path the app knows of, so the UI can't open just any path.
#[tauri::command]
fn open_session_file<R: Runtime>(
    app: AppHandle<R>,
    host: State<'_, Host>,
    session_id: String,
    operation_id: String,
) -> Result<(), CommandError> {
    let details =
        core::session_details(&session_id, &host.journal_dir()).map_err(CommandError::new)?;
    let op = details
        .operations
        .into_iter()
        .find(|op| op.id == operation_id)
        .ok_or_else(|| CommandError::new("That file isn't part of this Session."))?;
    let path = op
        .where_now()
        .ok_or_else(|| CommandError::new("That file can't be opened from here."))?;
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(CommandError::new)
}

/// Such files can't be moved there.
#[tauri::command]
fn on_another_disk(paths: Vec<PathBuf>, folder: PathBuf) -> bool {
    paths
        .iter()
        .any(|path| core::different_disks(path, &folder))
}

#[tauri::command]
fn grouping_models_status(models: State<'_, Arc<GroupingModels>>) -> models::Status {
    models.status()
}

#[tauri::command]
fn download_grouping_models(
    models: State<'_, Arc<GroupingModels>>,
) -> Result<models::Status, CommandError> {
    models.download().map_err(CommandError::new)
}

#[tauri::command]
fn pause_grouping_models(models: State<'_, Arc<GroupingModels>>) -> models::Status {
    models.pause()
}

#[tauri::command]
fn remove_grouping_models(
    models: State<'_, Arc<GroupingModels>>,
) -> Result<models::Status, CommandError> {
    models.remove().map_err(CommandError::new)
}

/// Used only once it has described a sample file.
#[tauri::command]
async fn download_describing_model(
    models: State<'_, Arc<GroupingModels>>,
    link: Option<String>,
) -> Result<models::Status, CommandError> {
    let models = Arc::clone(&models);
    // Asking Hugging Face about the file goes over the network.
    blocking(move || models.download_custom(link)).await
}

#[tauri::command]
fn pause_describing_model(models: State<'_, Arc<GroupingModels>>) -> models::Status {
    models.pause_custom()
}

#[tauri::command]
fn remove_describing_model(
    models: State<'_, Arc<GroupingModels>>,
) -> Result<models::Status, CommandError> {
    models.remove_custom().map_err(CommandError::new)
}

#[tauri::command]
fn use_describing_model(
    models: State<'_, Arc<GroupingModels>>,
    picked: bool,
) -> Result<models::Status, CommandError> {
    models.use_custom(picked).map_err(CommandError::new)
}

/// `multi_select_seen` hides the hint on selecting several items.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Onboarding {
    introduction_seen: bool,
    multi_select_seen: bool,
}

#[tauri::command]
fn onboarding(host: State<'_, Host>) -> Result<Onboarding, CommandError> {
    // Unreadable is the same as nothing seen: the introduction shows again.
    Ok(core::read_section(&host.settings(), "onboarding").unwrap_or_default())
}

#[tauri::command]
fn save_onboarding(host: State<'_, Host>, onboarding: Onboarding) -> Result<(), CommandError> {
    core::save_section(&host.settings(), "onboarding", onboarding).map_err(CommandError::new)
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadingPace {
    /// Seconds; recent analyses weigh more (see `updatedAverage` in the UI).
    seconds_per_file: f64,
}

#[tauri::command]
fn reading_pace(host: State<'_, Host>) -> Result<Option<f64>, CommandError> {
    // Unreadable is the same as no history: the estimate starts over.
    let saved: Option<ReadingPace> = core::read_section(&host.settings(), "readingPace");
    Ok(saved.map(|pace| pace.seconds_per_file))
}

#[tauri::command]
fn save_reading_pace(host: State<'_, Host>, seconds_per_file: f64) -> Result<(), CommandError> {
    core::save_section(
        &host.settings(),
        "readingPace",
        ReadingPace { seconds_per_file },
    )
    .map_err(CommandError::new)
}

/// The commands and the state they share, without the menu, plugins or
/// [`start`], so tests can build the same app on a mock runtime.
pub fn with_commands<R: Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    builder
        .manage(Scans::default())
        .manage(Analysing::default())
        .manage(Scanning::default())
        .manage(Running::default())
        .invoke_handler(tauri::generate_handler![
            load_config,
            change_setting,
            reset_settings,
            scan_root_warning,
            scan,
            find_duplicates,
            cancel_scan,
            end_scan,
            cancel_run,
            run_plan,
            undo,
            redo_operations,
            retry_operations,
            session_details,
            list_sessions,
            delete_all_sessions,
            forget_all_files,
            recent_scan_roots,
            remove_recent_scan_root,
            grouping_models_status,
            download_grouping_models,
            pause_grouping_models,
            remove_grouping_models,
            download_describing_model,
            pause_describing_model,
            remove_describing_model,
            use_describing_model,
            onboarding,
            save_onboarding,
            rule_overlaps,
            rule_folders,
            analyse_loose_files,
            files_to_read,
            cancel_analysis,
            clear_grouping_cards,
            reading_pace,
            save_reading_pace,
            build_review_plan,
            build_emptied_folders_plan,
            open_file,
            open_session_file,
            on_another_disk,
            menu::set_menu_state,
            menu::show_context_menu
        ])
}

/// The Grouping Models download into `host`'s data folder.
pub fn start<R: Runtime>(app: &AppHandle<R>, host: Host, models: [Model; 2]) {
    let folder = host.path(MODELS_FOLDER_NAME);
    let events = app.clone();
    let send = move |status: &models::Status| {
        // No window to tell is fine: the download goes on.
        let _ = events.emit(models::STATUS_EVENT, status);
    };
    app.manage(Arc::new(GroupingModels::new(
        host.clone(),
        folder,
        models,
        Box::new(send),
    )));
    app.manage(host);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // For tuning the grouping: prompts hold file contents, so only while
    // developing (`prompts/` is ignored by git).
    #[cfg(debug_assertions)]
    grouping::trace_to(concat!(env!("CARGO_MANIFEST_DIR"), "/../prompts"));
    with_commands(tauri::Builder::default())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            if std::env::args().any(|arg| arg == SELF_CHECK_FLAG) {
                let code = match self_check(app.handle()) {
                    Ok(()) => {
                        eprintln!("self-check passed");
                        0
                    }
                    Err(problem) => {
                        eprintln!("self-check failed: {problem}");
                        1
                    }
                };
                std::process::exit(code);
            }
            let host = Host::system(app.handle())?;
            if let Err(e) = core::move_old_settings(&host.settings()) {
                eprintln!("Couldn't move the old settings files: {e}");
            }
            start(app.handle(), host, models::default_models());
            menu::install(app.handle())?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
