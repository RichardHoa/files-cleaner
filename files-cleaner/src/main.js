// Review is kept while another screen shows, so View › Review can go back to it unchanged.
import * as history from "./screens/history/history.js";
import * as home from "./screens/home/home.js";
import * as review from "./screens/review/review.js";
import * as rules from "./screens/rules/rules.js";
import * as session from "./screens/session/session.js";
import * as settings from "./screens/settings/settings.js";
import { cancelAnalysis, findDuplicates, pathSeparator, recentScanRoots, scan } from "./shared/api.js";
import { splitPath, timeLeft } from "./shared/format.js";
import { refreshMenu, screenMenu, setAppMenu, setScreenMenu } from "./shared/menus.js";
import { showIntroduction, showIntroductionOnce } from "./shared/introduction.js";

const root = document.querySelector("#app");

// `{ nodes, menu }` of the Review screen, while it can be gone back to.
let kept = null;
let reviewShown = false;

const nav = {
  /** `start` comes from the menu bar: `{ pick: true }` or `{ folder }`. */
  home: (start = null) => show(home, start),
  review: (result, duplicates) => {
    dropKeptReview();
    show(review, result, duplicates);
    reviewShown = true;
    kept = { nodes: null, menu: null };
  },
  backToReview: () => {
    if (!kept || reviewShown) return;
    root.replaceChildren(...kept.nodes);
    reviewShown = true;
    setScreenMenu(kept.menu);
  },
  leaveReview: () => {
    kept = null;
    reviewShown = false;
  },
  history: (page) => show(history, page),
  /** `from` is the History page to go Back to; `result` an action's `{ summary, action, done }`. */
  session: (sessionId, from = null, result = null) => show(session, sessionId, from, result),
  settings: () => show(settings),
  /** `from` says where Back returns. */
  rules: (from = "home") => show(rules, from),
  /** After Forget all files, nothing shown may still name the user's files. */
  forgotten: () => {
    dropKeptReview();
    showRecent();
  },
};
// A new scan ends the Review kept, and the reading it may still be doing.
nav.steps = stepFlow({ findDuplicates, scan: (...args) => (dropKeptReview(), scan(...args)) }, nav);

/** Its reading would otherwise go on unseen. */
function dropKeptReview() {
  if (kept && !reviewShown) cancelAnalysis().catch(() => {});
  nav.leaveReview();
}

function show(screen, ...args) {
  if (reviewShown) kept = { nodes: [...root.childNodes], menu: screenMenu() };
  reviewShown = false;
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
  recent: recent.map(({ path }) => ({ label: splitPath(path, pathSeparator).name, action: () => nav.home({ folder: path }) })),
  review: kept && !reviewShown ? nav.backToReview : null,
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

export function stepFlow(api, nav, now = () => performance.now()) {
  return {
    /** `cancelled()` is asked again at the end, as Cancel may come too late to stop the commands. */
    async scanFolder(scanRoot, onProgress, cancelled = () => false) {
      const estimate = scanTimeLeft(now);
      const result = await api.scan(scanRoot, () => onProgress(ESTIMATING));
      const duplicates = await api.findDuplicates((progress) => onProgress(estimate(progress)));
      if (!cancelled()) nav.review(result, duplicates);
    },
  };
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
