// Payload shapes are the Rust types serialised in src-tauri. All reject with its `CommandError`.
const { invoke, Channel } = window.__TAURI__.core;
const dialog = window.__TAURI__.dialog;
const opener = window.__TAURI__.opener;
const events = window.__TAURI__.event;
// On the desktop the plugin never asks for permission, so the app asks the user itself.
const notification = window.__TAURI__.notification;
const appWindow = window.__TAURI__.window;

export const pathSeparator = window.__TAURI__.path.sep();

export const loadConfig = () => invoke("load_config");

/** A grouping `value` of null resets it. Nothing is saved if the value is invalid. */
export const changeSetting = (key, value) => invoke("change_setting", { change: { key, value } });

/** Works even when the config can't be read. */
export const resetSettings = () => invoke("reset_settings");

export const scanRootWarning = (scanRoot) => invoke("scan_root_warning", { scanRoot });

// Scans, readings and Sessions under way, so nothing they rely on is forgotten meanwhile.
let running = 0;
const runningListeners = new Set();

function tracked(promise) {
  const changed = () => runningListeners.forEach((listener) => listener());
  running += 1;
  changed();
  return promise.finally(() => {
    running -= 1;
    changed();
  });
}

export const somethingRunning = () => running > 0;

/** For waits that hold work up, such as a Scan waiting to read. */
export const whileRunning = tracked;

/** Returns a function that stops listening. */
export function onRunningChange(listener) {
  runningListeners.add(listener);
  return () => runningListeners.delete(listener);
}

// Lets a Cancel reach a scan that hasn't started yet. Starts from the time, so a reloaded page
// never reuses a cancelled scan's ID.
let scanId = Date.now();

export function scan(scanRoot, onProgress) {
  scanId += 1;
  const channel = new Channel();
  channel.onmessage = onProgress;
  return tracked(invoke("scan", { scanRoot, scanId, onProgress: channel }));
}

/** Also stops the search for duplicates after it. */
export const cancelScan = () => invoke("cancel_scan", { scanId });

/** "comparing" progress counts files, "checking" counts bytes. */
export function findDuplicates(scanRoot, onProgress) {
  const channel = new Channel();
  channel.onmessage = onProgress;
  return tracked(invoke("find_duplicates", { scanRoot, onProgress: channel }));
}

/** Its scan, duplicates and Plan are let go. */
export const endScan = (scanRoot) => invoke("end_scan", { scanRoot });

// These resolve to a `Summary`, whose `sessionId` is null after a Run that did nothing.

// Like `scanId`.
let lastRunId = Date.now();

/** For `cancelRun`, before the Run starts, as Scans run Sessions side by side. */
export const newRunId = () => ++lastRunId;

/** A cancelled Run resolves to the put-back's `Summary`, with `cancelled` set. */
export function runPlan(scanRoot, approved, runId, onProgress) {
  const channel = new Channel();
  channel.onmessage = onProgress;
  return tracked(invoke("run_plan", { scanRoot, approved, runId, onProgress: channel }));
}

/** False once the Run has finished: too late to put anything back. */
export const cancelRun = (runId) => invoke("cancel_run", { runId });

/** All of them if `operationIds` is null. Progress comes as a Run's does. */
export function undo(sessionId, operationIds, onProgress) {
  const channel = new Channel();
  channel.onmessage = onProgress;
  return tracked(invoke("undo", { sessionId, operationIds, onProgress: channel }));
}

export function redoOperations(sessionId, operationIds, onProgress) {
  const channel = new Channel();
  channel.onmessage = onProgress;
  return tracked(invoke("redo_operations", { sessionId, operationIds, onProgress: channel }));
}

export function retryOperations(sessionId, operationIds, onProgress) {
  const channel = new Channel();
  channel.onmessage = onProgress;
  return tracked(invoke("retry_operations", { sessionId, operationIds, onProgress: channel }));
}

export const sessionDetails = (sessionId) => invoke("session_details", { sessionId });

export const listSessions = (offset, limit) => invoke("list_sessions", { offset, limit });

/** Changes no file of the user's. Refused during a Run, Undo or Redo. */
export const deleteAllSessions = () => invoke("delete_all_sessions");

/** Sessions, cards, Recent Scan Roots and the reading pace; the settings stay. Refused like `deleteAllSessions`. */
export const forgetAllFiles = () => invoke("forget_all_files");

export const recentScanRoots = () => invoke("recent_scan_roots");

export const removeRecentScanRoot = (scanRoot) => invoke("remove_recent_scan_root", { scanRoot });

// `state` is "notInstalled", "downloading", "paused" or "installed"; `custom` is null unless the
// user picked a model.

export const groupingModelsStatus = () => invoke("grouping_models_status");

export const downloadGroupingModels = () => invoke("download_grouping_models");

export const pauseGroupingModels = () => invoke("pause_grouping_models");

export const removeGroupingModels = () => invoke("remove_grouping_models");

/** A null `link` resumes the stopped download. Used only once it passes its check. */
export const downloadDescribingModel = (link = null) => invoke("download_describing_model", { link });

export const pauseDescribingModel = () => invoke("pause_describing_model");

export const removeDescribingModel = () => invoke("remove_describing_model");

/** Nothing is downloaded either way. */
export const useDescribingModel = (picked) => invoke("use_describing_model", { picked });

export const onGroupingModelsStatus = (onStatus) => events.listen("grouping-models", (event) => onStatus(event.payload));

export const onboarding = () => invoke("onboarding");

export const saveOnboarding = (state) => invoke("save_onboarding", { onboarding: state });

// `basis` is "topic", "kind", "existing" or "rule".

/** No model runs, so these can be shown while the rest are read. */
export const ruleFolders = (scanRoot) => invoke("rule_folders", { scanRoot });

export const ruleOverlaps = (rules) => invoke("rule_overlaps", { rules });

/** Without `read`, it groups as if stopped at once. Rejects once `cancelAnalysis` stops it. */
export function analyseLooseFiles(scanRoot, onProgress, { read = true } = {}) {
  const channel = new Channel();
  channel.onmessage = onProgress;
  return tracked(invoke("analyse_loose_files", { scanRoot, read, onProgress: channel }));
}

/** 0 without the Grouping Models. Rejects once `cancelAnalysis` stops it. */
export const filesToRead = (scanRoot) => tracked(invoke("files_to_read", { scanRoot }));

/** The files read so far aren't read again next time. */
export const cancelAnalysis = (scanRoot) => invoke("cancel_analysis", { scanRoot });

export const clearGroupingCards = () => invoke("clear_grouping_cards");

/** Null before the first finished analysis. */
export const readingPace = () => invoke("reading_pace");

export const saveReadingPace = (secondsPerFile) => invoke("save_reading_pace", { secondsPerFile });

/** Null until turned on or off. */
export const notifications = async () => (await loadConfig()).config.notifications ?? null;

/** The plugin grants it on the desktop without asking: the OS asks the first time one is sent. */
export async function allowNotifications() {
  await changeSetting("notifications", true);
  if ((await notification.requestPermission()) === "granted") notification.sendNotification({ title: "Notifications are on" });
}

/** Not while the app is focused: the user already sees it. */
export async function notifyInBackground(title) {
  if ((await notifications()) !== true || (await appWindow.getCurrentWindow().isFocused())) return;
  notification.sendNotification({ title });
}

/**
 * Rejects if a name can't be a folder name. A Trash has no destination: only the OS knows where
 * it lands.
 */
export const buildReviewPlan = (scanRoot, duplicates, folders) => tracked(invoke("build_review_plan", { scanRoot, duplicates, folders }));

/** Only those still empty are planned. */
export const buildEmptiedFoldersPlan = (scanRoot, folders) => tracked(invoke("build_emptied_folders_plan", { scanRoot, folders }));

export const pickFolder = (title = "Pick a folder to clean") => dialog.open({ directory: true, multiple: false, title });

/** Such files can't be moved there. */
export const onAnotherDisk = (paths, folder) => invoke("on_another_disk", { paths, folder });

/** A Package is selected, not opened. */
export const revealInFileManager = (path) => opener.revealItemInDir(path);

export const openWebPage = (url) => opener.openUrl(url);

export const openFile = (scanRoot, path) => invoke("open_file", { scanRoot, path });

export const openSessionFile = (sessionId, operationId) => invoke("open_session_file", { sessionId, operationId });

export const setMenuState = (state) => invoke("set_menu_state", { state });

export const onMenuClick = (onClick) => events.listen("menu", (event) => onClick(event.payload));

export const showContextMenu = (items) => invoke("show_context_menu", { items });

export const onContextMenuChoice = (onChosen) => events.listen("context-menu", (event) => onChosen(event.payload));

export const askToStart = (title, message) => dialog.ask(message, { title, okLabel: "Start", cancelLabel: "Not now", kind: "info" });

export const askToConfirm = (question, okLabel) => dialog.ask(question, { okLabel, cancelLabel: "Cancel", kind: "info" });

export function describeError(error) {
  if (typeof error === "string") return error;
  if (error.line != null) return `${error.configPath}, line ${error.line}, column ${error.column}: ${error.message}`;
  if (error.configPath) return `${error.configPath}: ${error.message}`;
  return error.message;
}
