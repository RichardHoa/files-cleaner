import {
  cancelScan,
  describeError,
  listSessions,
  loadConfig,
  pathSeparator,
  pickFolder,
  recentScanRoots,
  removeRecentScanRoot,
  scanRootWarning,
} from "../../shared/api.js";
import { el, icon, progressBar, showWarning } from "../../shared/dom.js";
import { count, relativeTime, splitPath } from "../../shared/format.js";
import { refreshMenu, setScreenMenu, withShortcut } from "../../shared/menus.js";
import { undoSections } from "../../shared/outcomes.js";
import { noSessions, sessionList } from "../history/history.js";

const LATEST_SESSIONS = 3;
// In ms.
const SCAN_SHOWN_AFTER = 400;

// Stages in which an open Scan is still at work.
const WORKING = new Set(["scanning", "waiting", "reading", "running"]);

// The one scan under way, `{ root, line, progress, cancelled }`, kept here as it outlives the Home that
// started it: a Home shown again finds it.
let current = null;
// The Home shown, as its status line is where the scan reports.
let shownHome = null;

export function render(root, nav, start = null) {
  const badge = el("button", { type: "button", className: "config-badge" });
  const rulesButton = el("button", { type: "button", className: "config-badge", title: "How files are sorted at every scan" }, "Rules");
  rulesButton.addEventListener("click", () => nav.rules("home"));
  const configError = el("p", { className: "status error" });
  const tiles = el("div", { className: "tiles" });
  const status = el("p", { className: "status" });
  const stopButton = el("button", { type: "button", className: "stop" }, "Stop scanning");
  const scanActions = el("p", { hidden: true }, stopButton);
  const openScans = openScansView(nav);
  const sessions = el("div");
  const seeAll = el("button", { type: "button", className: "link", hidden: true });
  seeAll.addEventListener("click", () => nav.history(1));

  root.append(
    el("header", { className: "home-header" }, el("h1", {}, "Files Cleaner"), el("div", { className: "home-header-actions" }, rulesButton, badge)),
    configError,
    openScans.node,
    el("p", { className: "lead" }, "Pick a folder to clean"),
    tiles,
    status,
    scanActions,
    el("div", { className: "section-head" }, el("h2", {}, "Sessions"), seeAll),
    sessions,
  );

  // Asking about a protected folder, before its scan starts.
  let confirming = false;
  const scanning = () => confirming || Boolean(current);
  setScreenMenu(() => (scanning() ? { newScan: null, recent: [] } : {}));
  const cancel = () => {
    if (!current || current.cancelled) return;
    current.cancelled = true;
    drawScanning();
    cancelScan().catch((error) => showWarning(status, describeError(error)));
  };
  stopButton.addEventListener("click", cancel);
  const onScansChange = () => {
    // Home was left: what changes now belongs to the screen shown.
    if (!stopButton.isConnected) {
      stopListening();
      document.removeEventListener("keydown", cancelOnEscape);
      return;
    }
    // A folder picked for the first time has no tile yet.
    if (shownScans().some((scan) => !tiles.querySelector(`[data-path="${CSS.escape(scan.root)}"]`))) redrawTiles();
    drawScanning();
  };
  const stopListening = nav.onScansChange(onScansChange);
  const cancelOnEscape = (event) => {
    if (!stopButton.isConnected) return onScansChange();
    if (event.key === "Escape") cancel();
  };
  document.addEventListener("keydown", cancelOnEscape);

  function drawScanning() {
    if (!stopButton.isConnected) return;
    const open = shownScans();
    tiles.classList.toggle("busy", confirming || Boolean(current?.shown));
    scanActions.hidden = !current?.shown;
    stopButton.disabled = Boolean(current?.cancelled);
    stopButton.textContent = current?.cancelled ? "Stopping…" : "Stop scanning";
    drawTiles(tiles, open);
    openScans.draw(open, current);
    refreshMenu();
  }

  // A scan over at once goes straight to its Review, without its progress flashing up first.
  function shownScans() {
    return nav.scans().filter((scan) => !(scan.root === current?.root && !current.shown));
  }

  shownHome = { draw: drawScanning, scansChanged: onScansChange, status };

  const startScan = async (folder) => {
    // As from the Scans list: an open Scan is gone back to, not replaced by a new scan.
    if (nav.scans().some((scan) => scan.root === folder && scan.stage !== "scanning")) return nav.openScan(folder);
    if (scanning()) return;
    // Before the protected-folder question, as it can't be scanned either way.
    const refused = nav.steps.refusal(folder);
    if (refused) return showWarning(status, refused);
    confirming = true;
    drawScanning();
    let warning = null;
    try {
      warning = await scanRootWarning(folder);
    } catch (error) {
      confirming = false;
      drawScanning();
      return showWarning(status, describeError(error));
    }
    const confirmed = !warning || (await confirmScan(status, warning));
    confirming = false;
    if (!confirmed) {
      status.replaceChildren();
      return drawScanning();
    }
    status.replaceChildren();
    const scan = { root: folder, line: "Scanning…", progress: null, cancelled: false, shown: false };
    current = scan;
    setTimeout(() => {
      scan.shown = true;
      shownHome.scansChanged();
    }, SCAN_SHOWN_AFTER);
    try {
      await nav.steps.scanFolder(
        folder,
        (line, progress) => {
          scan.line = line;
          scan.progress = progress;
          shownHome.draw();
        },
        () => scan.cancelled,
      );
      shownHome.status.replaceChildren();
    } catch (error) {
      // The scan or the search for duplicates failed as a whole, or was cancelled.
      if (scan.cancelled) shownHome.status.replaceChildren();
      else showWarning(shownHome.status, describeError(error));
    } finally {
      if (current === scan) current = null;
      shownHome.draw();
    }
  };

  const pick = async () => {
    if (scanning()) return;
    const folder = await pickFolder();
    if (folder) startScan(folder);
  };

  badge.addEventListener("click", () => nav.settings());

  showConfig(badge, configError);
  const redrawTiles = () => showTiles(tiles, startScan, pick, shownScans, drawScanning);
  redrawTiles();
  showSessions(sessions, seeAll, nav);
  drawScanning();

  if (start?.pick) pick();
  else if (start?.folder) startScan(start.folder);
}

/**
 * Choosing one opens its Review; one still scanning has none yet. Rows are kept from draw to draw,
 * so their progress bars glide instead of starting over at each update.
 */
function openScansView(nav) {
  const list = el("ul", { className: "sessions open-scans" });
  const node = el("section", { hidden: true }, el("div", { className: "section-head" }, el("h2", {}, "Scans")), list);
  const rows = new Map();

  const row = (root, name) => {
    const text = el("span", { className: "open-scan-text" });
    const bar = progressBar("open-scan-progress");
    const item = el(
      "li",
      { className: "session open-scan", title: root },
      el("div", { className: "open-scan-row" }, el("span", { className: "session-root" }, name), text),
      bar.node,
    );
    const open = () => item.tabIndex === 0 && nav.openScan(root);
    item.addEventListener("click", open);
    item.addEventListener("keydown", (event) => {
      if (event.key === "Enter" && event.target === item) open();
    });
    return { item, text, bar };
  };

  return {
    node,
    draw(open, current) {
      node.hidden = open.length === 0;
      for (const [root, { item }] of rows) {
        if (open.some((scan) => scan.root === root)) continue;
        item.remove();
        rows.delete(root);
      }
      for (const scan of open) {
        if (!rows.has(scan.root)) {
          rows.set(scan.root, row(scan.root, scan.name));
          list.append(rows.get(scan.root).item);
        }
        const { item, text, bar } = rows.get(scan.root);
        const live = scan.stage === "scanning" && current?.root === scan.root;
        const working = WORKING.has(scan.stage);
        const progress = live ? current.progress : scan.progress;
        item.classList.toggle("working", working);
        item.classList.toggle("scanning", scan.stage === "scanning");
        item.tabIndex = scan.stage === "scanning" ? -1 : 0;
        text.textContent = live ? (current.cancelled ? "Stopping…" : current.line) : scan.text;
        bar.node.hidden = !working;
        bar.set(progress?.finished ?? 0, progress?.total ?? 0);
      }
    },
  };
}

async function showConfig(badge, errorLine) {
  try {
    await loadConfig();
    badge.classList.remove("error");
    badge.title = withShortcut("Open Settings", "settings");
    badge.replaceChildren(icon("settings"), "Settings");
    errorLine.textContent = "";
  } catch (error) {
    badge.classList.add("error");
    badge.title = withShortcut("Open Settings", "settings");
    badge.replaceChildren(icon("settings"), "Settings: config error");
    errorLine.textContent = describeError(error);
  }
}

/** How a working Scan is going is told by its row in Scans; its tile only points there. */
function drawTiles(node, open) {
  for (const tile of node.querySelectorAll("[data-path]")) {
    const scan = open.find(({ root }) => root === tile.dataset.path);
    const working = WORKING.has(scan?.stage);
    tile.classList.toggle("open", Boolean(scan));
    tile.classList.toggle("scanning", scan?.stage === "scanning");
    tile.classList.toggle("working", working);
    tile.querySelector(".tile-when").textContent = scan && !working ? scan.text : tile.dataset.when;
  }
}

async function showTiles(node, startScan, pick, openScans, drawn) {
  const pickTile = el(
    "button",
    {
      type: "button",
      className: "tile pick-tile",
      title: "Duplicates are found anywhere inside. Only files directly in the folder are sorted into folders.",
    },
    icon("plus", "tile-icon"),
    el("span", { className: "tile-name" }, "Pick folder"),
    el("span", { className: "tile-detail" }, "Choose any folder to clean"),
  );
  pickTile.addEventListener("click", pick);

  let recent = [];
  try {
    recent = await recentScanRoots();
  } catch {
    // Only the shortcut is lost; picking still works.
  }
  const unlisted = openScans()
    .filter(({ root }) => !recent.some(({ path }) => path === root))
    .map(({ root }) => ({ path: root, lastScanned: Date.now(), exists: true }));
  const redraw = () => showTiles(node, startScan, pick, openScans, drawn);
  node.replaceChildren(...[...unlisted, ...recent].map((folder) => recentTile(folder, startScan, redraw)), pickTile);
  drawn();
}

function recentTile({ path, lastScanned, exists }, startScan, redraw) {
  const { name, parent } = splitPath(path, pathSeparator);
  const remove = el("button", { type: "button", className: "tile-remove", title: "Remove from this list" }, icon("close"));
  remove.ariaLabel = `Remove ${name} from this list`;
  remove.addEventListener("click", async (event) => {
    event.stopPropagation();
    try {
      await removeRecentScanRoot(path);
    } finally {
      redraw();
    }
  });
  const tile = el(
    "div",
    { className: exists ? "tile" : "tile missing", title: exists ? `Scan ${path}` : `Not found: ${path}` },
    icon("folder", "tile-icon"),
    el("span", { className: "tile-name" }, name),
    el("span", { className: "tile-detail path" }, parent),
    el("span", { className: "tile-detail tile-when" }, exists ? relativeTime(lastScanned) : "Folder not found"),
    remove,
  );
  tile.dataset.path = path;
  tile.dataset.when = exists ? relativeTime(lastScanned) : "Folder not found";
  // Not a <button>: it holds the remove button, and buttons can't nest.
  tile.role = "button";
  tile.ariaDisabled = String(!exists);
  tile.tabIndex = exists ? 0 : -1;
  if (exists) {
    tile.addEventListener("click", () => startScan(path));
    tile.addEventListener("keydown", (event) => {
      if ((event.key === "Enter" || event.key === " ") && event.target === tile) {
        event.preventDefault();
        startScan(path);
      }
    });
  }
  return tile;
}

async function showSessions(node, seeAll, nav, undoResult = null) {
  let page;
  try {
    page = await listSessions(0, LATEST_SESSIONS);
  } catch (error) {
    node.replaceChildren(el("p", { className: "status error" }, describeError(error)));
    return;
  }
  seeAll.hidden = page.total === 0;
  seeAll.textContent = `See all (${count(page.total)})`;
  const list =
    page.sessions.length > 0
      ? sessionList(page.sessions, {
          open: (id) => nav.session(id),
          undone: (result) => showSessions(node, seeAll, nav, result),
        })
      : noSessions();
  node.replaceChildren(...(undoResult ? undoSections(undoResult, pathSeparator) : []), list);
}

function confirmScan(node, warning) {
  return new Promise((resolve) => {
    const scanAnyway = el("button", { type: "button", className: "primary" }, "Scan anyway");
    const cancel = el("button", { type: "button" }, "Cancel");
    scanAnyway.addEventListener("click", () => resolve(true));
    cancel.addEventListener("click", () => resolve(false));
    node.classList.remove("error");
    node.replaceChildren(el("span", { className: "warning" }, `${warning}.`), el("div", { className: "actions" }, scanAnyway, cancel));
  });
}
