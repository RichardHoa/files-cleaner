// Each open Scan's Review is kept while another screen shows, so Home and View › Scans can go back
// to it unchanged, and its reading or Session goes on meanwhile.
import * as history from "./screens/history/history.js";
import * as home from "./screens/home/home.js";
import * as review from "./screens/review/review.js";
import * as rules from "./screens/rules/rules.js";
import * as session from "./screens/session/session.js";
import * as settings from "./screens/settings/settings.js";
import { endScan, findDuplicates, pathSeparator, recentScanRoots, scan } from "./shared/api.js";
import { count, splitPath, timeLeft } from "./shared/format.js";
import { refreshMenu, screenMenu, setAppMenu, setScreenMenu } from "./shared/menus.js";
import { showIntroduction, showIntroductionOnce } from "./shared/introduction.js";

const root = document.querySelector("#app");

// By Scan Root: `{ root, name, stage, text, nodes, menu, abandon }`. `stage` is "scanning",
// "waiting", "reading", "running" or "ready"; `text` says it to the user.
const scans = new Map();
const scanListeners = new Set();
let shownScan = null;
let shownScreen = null;

function scansChanged() {
  scanListeners.forEach((listener) => listener());
  refreshMenu();
}

const nav = {
  /** `start` comes from the menu bar: `{ pick: true }` or `{ folder }`. */
  home: (start = null) => show(home, start),
  /** Shown at once if the scan was started from the Home still shown, else kept for later. */
  review: (result, duplicates) => {
    const scan = scans.get(result.root);
    if (!scan) return;
    const control = scanControl(scan);
    if (shownScreen === home) {
      show(review, result, duplicates, control);
      shownScan = scan.root;
      return;
    }
    const holder = document.createElement("div");
    const menu = screenMenu();
    review.render(holder, nav, result, duplicates, control);
    scan.nodes = [...holder.childNodes];
    scan.menu = screenMenu();
    setScreenMenu(menu);
  },
  openScan: (scanRoot) => {
    const scan = scans.get(scanRoot);
    if (!scan?.nodes || shownScan === scanRoot) return;
    keepShownScan();
    shownScreen = review;
    shownScan = scanRoot;
    root.replaceChildren(...scan.nodes);
    setScreenMenu(scan.menu);
    window.scrollTo(0, 0);
    showRecent();
  },
  /** `[{ root, name, stage, text, progress }]`, oldest first; `progress` is `{ finished, total }` or null. */
  scans: () => [...scans.values()].map(({ root: scanRoot, name, stage, text, progress }) => ({ root: scanRoot, name, stage, text, progress })),
  /** Returns a function that stops listening. */
  onScansChange: (listener) => {
    scanListeners.add(listener);
    return () => scanListeners.delete(listener);
  },
  scanStarted: (scanRoot) => {
    endOpenScan(scanRoot, { replaced: true });
    scans.set(scanRoot, { root: scanRoot, name: splitPath(scanRoot, pathSeparator).name, stage: "scanning", text: "Scanning…", progress: null });
    scansChanged();
  },
  scanStage: (scanRoot, stage, text, progress = null) => {
    const scan = scans.get(scanRoot);
    if (!scan || (scan.stage === stage && scan.text === text)) return;
    Object.assign(scan, { stage, text, progress });
    scansChanged();
  },
  endScan: (scanRoot) => endOpenScan(scanRoot),
  history: (page) => show(history, page),
  /** `from` is the History page to go Back to; `result` an action's `{ summary, action, done }`. */
  session: (sessionId, from = null, result = null) => show(session, sessionId, from, result),
  settings: () => show(settings),
  /** `from` says where Back returns. */
  rules: (from = "home") => show(rules, from),
  /** After Forget all files, nothing shown may still name the user's files. */
  forgotten: () => {
    [...scans.keys()].forEach((scanRoot) => endOpenScan(scanRoot));
    showRecent();
  },
};
nav.steps = stepFlow({ findDuplicates, scan }, nav);

/** What a Review uses to say how its Scan is going, and to end it. */
function scanControl(scan) {
  return {
    stage: (stage, text, progress) => nav.scanStage(scan.root, stage, text, progress),
    end: () => endOpenScan(scan.root),
    shown: () => shownScan === scan.root,
    /** Called when the Scan ends while its reading may still go on. */
    onAbandon: (abandon) => (scan.abandon = abandon),
  };
}

/** A replaced Scan's scan is replaced by the new one, so it isn't let go. */
function endOpenScan(scanRoot, { replaced = false } = {}) {
  const scan = scans.get(scanRoot);
  if (!scan) return;
  scans.delete(scanRoot);
  scan.abandon?.();
  if (!replaced) endScan(scanRoot).catch(() => {});
  if (shownScan === scanRoot) shownScan = null;
  scansChanged();
}

function keepShownScan() {
  const scan = scans.get(shownScan);
  if (scan) {
    scan.nodes = [...root.childNodes];
    scan.menu = screenMenu();
  }
  shownScan = null;
}

function show(screen, ...args) {
  keepShownScan();
  shownScreen = screen;
  setScreenMenu(null);
  root.replaceChildren();
  window.scrollTo(0, 0);
  screen.render(root, nav, ...args);
  showRecent();
}

// Read again whenever the screen changes, as any scan may have changed it.
let recent = [];
async function showRecent() {
  try {
    recent = (await recentScanRoots()).filter((folder) => folder.exists);
  } catch {
    recent = [];
  }
  refreshMenu();
}

setAppMenu(() => ({
  newScan: () => nav.home({ pick: true }),
  // An open Scan is gone back to directly: through Home, Home would flash up first.
  recent: recent.map(({ path }) => ({
    label: splitPath(path, pathSeparator).name,
    action: () => (scans.has(path) && scans.get(path).stage !== "scanning" ? nav.openScan(path) : nav.home({ folder: path })),
  })),
  // A Scan still scanning has no Review yet: its progress is on Home.
  scans: [...scans.values()].map((scan) => ({
    label: `${scan.name} (${scan.text.toLowerCase()})`,
    action: () => (scan.nodes ? nav.openScan(scan.root) : nav.home()),
  })),
  rules: () => nav.rules(),
  history: () => nav.history(1),
  settings: () => nav.settings(),
  help: showIntroduction,
}));

// No root in the tests, which only want the steps.
if (root) {
  nav.home();
  showIntroductionOnce();
}

/** Given its commands, so the order can be tested. */

export function stepFlow(api, nav, now = () => performance.now(), separator = pathSeparator) {
  return {
    /**
     * Two Scans never touch the same files. A Scan of the same folder is replaced, unless it is
     * scanning or running a Session.
     */
    refusal(scanRoot) {
      const open = scanInTheWay(nav.scans(), scanRoot, separator);
      return open ? `${open.name} is already being scanned` : null;
    },
    /**
     * `onProgress(line, progress)`, `progress` being `{ finished, total }` once there is a total.
     * `cancelled()` is asked again at the end, as Cancel may come too late to stop the commands.
     */
    async scanFolder(scanRoot, onProgress, cancelled = () => false) {
      const refused = this.refusal(scanRoot);
      if (refused) throw { message: refused };
      nav.scanStarted(scanRoot);
      try {
        const estimate = scanTimeLeft(now);
        const result = await api.scan(scanRoot, ({ found }) => onProgress(`Found ${count(found)} files`, null));
        const duplicates = await api.findDuplicates(scanRoot, (progress) => onProgress(estimate(progress), progress));
        if (cancelled()) nav.endScan(scanRoot);
        else nav.review(result, duplicates);
      } catch (error) {
        nav.endScan(scanRoot);
        throw error;
      }
    },
  };
}

const BUSY = new Set(["scanning", "running"]);

export function scanInTheWay(open, scanRoot, separator) {
  const within = (path, folder) => path === folder || path.startsWith(folder.endsWith(separator) ? folder : folder + separator);
  return (
    open.find((scan) => {
      if (scan.root === scanRoot) return BUSY.has(scan.stage);
      return within(scanRoot, scan.root) || within(scan.root, scanRoot);
    }) ?? null
  );
}

// The walk has no total to measure against, so only the duplicate search is estimated.
const ESTIMATING = "Estimating time left…";

/**
 * Each phase counts its own unit ("comparing" files, "checking" bytes), so its pace is measured
 * from its own first update, over the whole phase as a byte count has no fixed step.
 */
export function scanTimeLeft(now) {
  let phase = null;
  let start = null;
  return (progress) => {
    const sample = { at: now(), finished: progress.finished };
    if (progress.phase !== phase) {
      phase = progress.phase;
      start = sample;
    }
    const left = timeLeft(start.at, [start, sample], progress.total);
    return left ? left[0].toUpperCase() + left.slice(1) : ESTIMATING;
  };
}
