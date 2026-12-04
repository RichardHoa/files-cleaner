// Each pane's blue button runs its own part of the Plan as one Session. While one runs, the
// others wait, so two Sessions never change the same folder at once.
import { buildEmptiedFoldersPlan, buildReviewPlan, pathSeparator, runPlan } from "../../shared/api.js";
import { busy, el, showStatus, showWarning } from "../../shared/dom.js";
import { count, formatSize, plural } from "../../shared/format.js";
import { refreshMenu } from "../../shared/menus.js";
import { NOT_STARTED, describeNothingDone, describeWarning, notPutBack, runStop, showRunProgress, showStopped } from "../../shared/outcomes.js";
import { copiesText } from "./review-choices.js";

const files = (n) => plural(n, "file");

const WORDS = {
  duplicates: { verb: "Trashing", of: copiesText, every: "every copy", done: "trashed" },
  folders: { verb: "Moving", of: files, every: "every file", done: "moved" },
  left: { verb: "Trashing", of: files, every: "every file", done: "trashed" },
  emptied: { verb: "Trashing", of: (n) => plural(n, "folder"), every: "every folder", done: "trashed" },
};

/** Unsorted is what the reading leaves, so it waits on it too. */
const READ_PANES = new Set(["folders", "left"]);

/** A choice, or several picked, is part of the Suggested Folders. */
export const paneOf = (current) => (current === "duplicates" || current === "left" || current === "emptied" ? current : "folders");

/** Blocked Operations are passed too: the Run skips them and lists them under Needs attention. */
const approvedIds = (plan, pane) =>
  plan.operations
    .filter((op) => (pane === "emptied" ? op.reason.type === "emptiedFolder" && !op.error : op.reason.type !== "emptiedFolder" && (op.ticked || Boolean(op.error))))
    .map((op) => op.id);

export function sessions(ctx, result) {
  const { nav, state, view } = ctx;
  const back = el("button", { type: "button" }, "Back");
  const run = el("button", { type: "button", className: "primary" });
  const status = el("p", { className: "status review-run-status" });
  const stop = runStop();
  let runningPane = null;
  const skipped = skippedLine(result);
  const totalSize = result.entries.reduce((sum, entry) => sum + entry.size, 0);

  const node = el(
    "div",
    {},
    el("div", { className: "actions" }, back),
    el(
      "header",
      { className: "plan-head" },
      el(
        "div",
        {},
        el("h1", { title: result.root }, ctx.rootName),
        el(
          "p",
          { className: "lead" },
          `${plural(result.entries.length, "item")} · ${formatSize(totalSize)}`,
          ...(skipped ? [" · ", skippedPopover(skipped)] : []),
        ),
      ),
      el("div", { className: "review-run" }, el("div", { className: "actions" }, run), el("div", { className: "review-run-progress" }, status)),
    ),
  );

  function skippedPopover({ label, detail: text }) {
    const toggle = el("button", { type: "button", className: "skipped-line", ariaExpanded: "false" }, label);
    const detail = el("div", { className: "row-menu skipped-detail", hidden: true }, text);
    const wrap = el("span", { className: "skipped" }, toggle, detail);
    const show = (open) => {
      detail.hidden = !open;
      toggle.ariaExpanded = String(open);
    };
    toggle.addEventListener("click", () => show(detail.hidden));
    document.addEventListener("click", (event) => wrap.contains(event.target) || show(false));
    wrap.addEventListener("keydown", (event) => {
      if (event.key !== "Escape" || detail.hidden) return;
      show(false);
      toggle.focus();
    });
    return wrap;
  }

  back.addEventListener("click", () => nav.back());
  run.addEventListener("click", () => {
    const pane = paneOf(view.current);
    if (view.running) return pane === runningPane && stop.stop(drawHeader);
    if (READ_PANES.has(pane) && ctx.reading.stoppable()) return ctx.reading.stop();
    approve(pane);
  });

  /** The menu bar and the Scan's stage too, as both follow what runs. */
  function drawHeader() {
    refreshMenu();
    ctx.reportStage();
    const pane = paneOf(view.current);
    run.classList.replace("stop", "primary");
    run.title = "";
    if (view.running && pane === runningPane) return stop.draw(run);
    run.disabled = true;
    if (view.running) {
      run.textContent = "Waiting…";
      return;
    }
    if (READ_PANES.has(pane) && ctx.reading.stoppable()) {
      run.classList.replace("primary", "stop");
      run.textContent = ctx.reading.stopping() ? "Stopping…" : "Stop reading";
      run.disabled = ctx.reading.stopping();
      return;
    }
    if (READ_PANES.has(pane) && state.phase !== "ready") {
      run.textContent = state.phase === "stopped" ? "No folders" : "Waiting for folders…";
      return;
    }
    const approval = state.approval(pane);
    run.textContent = approval.label;
    run.disabled = approval.count === 0 || approval.blocked;
  }

  async function approve(pane) {
    const approval = state.approval(pane);
    if (approval.count === 0 || approval.blocked) return;
    const words = WORDS[pane];
    view.running = true;
    runningPane = pane;
    stop.start();
    ctx.redraw.pane();
    ctx.reportStage();
    let plan = null;
    const summary = await busy(status, [], "Planning…", async () => {
      plan = pane === "emptied" ? await buildEmptiedFoldersPlan(ctx.scanRoot, approval.emptied) : await buildReviewPlan(ctx.scanRoot, approval.duplicates, approval.folders);
      if (stop.asked) return NOT_STARTED;
      return runPlan(ctx.scanRoot, approvedIds(plan, pane), stop.runId, showRunProgress(status, words));
    });
    // When the Run's `Summary` isn't `cancelled`, the Stop came too late.
    const tooLate = stop.asked;
    if (summary?.cancelled) {
      const notBack = notPutBack(summary);
      state.settled(notBack);
      showStopped(status, notBack, words);
    } else if (summary) {
      state.settled(summary.done);
      const warning = describeWarning(summary, { action: "run", done: words.done, separator: pathSeparator });
      const done = summary.done.filter((outcome) => outcome.kind !== "createFolder").length;
      // A Run that did nothing keeps no Session.
      if (!summary.sessionId) showWarning(status, describeNothingDone(summary, words.done, pathSeparator));
      else if (warning) showWarning(status, warning);
      else showStatus(status, `${tooLate ? "Too late to stop · " : ""}${words.of(done)} ${words.done} · undo from History`);
    }
    if (summary && plan && (pane === "folders" || pane === "emptied")) await findEmptied(plan);
    stop.finish();
    view.running = false;
    runningPane = null;
    if (summary?.sessionId && !summary.cancelled && state.nothingLeft()) {
      const shown = ctx.scan.shown();
      ctx.scan.end();
      // Left meanwhile: the user is elsewhere, and History has the Session.
      if (shown) nav.session(summary.sessionId, null, { summary, action: "run", done: words.done, tooLate });
      return;
    }
    showStillListed();
  }

  /**
   * Only a Move can leave a folder empty, and only once it has run is the folder really empty, so
   * the folders it would empty are checked again now.
   */
  async function findEmptied(plan) {
    const emptiedByMove = plan.operations.filter((op) => op.reason.type === "emptiedFolder" && !op.error).map((op) => op.source);
    const folders = [...new Set([...state.emptied.map((op) => op.source), ...emptiedByMove])];
    if (folders.length === 0) return;
    try {
      const emptied = await buildEmptiedFoldersPlan(ctx.scanRoot, folders);
      state.setEmptied(emptied.operations.filter((op) => op.reason.type === "emptiedFolder"));
    } catch {
      // The Emptied Folders stay as they were; the folders can still be trashed from Finder.
    }
  }

  /** The pane shown may have been run empty, so something else is shown. */
  function showStillListed() {
    if (view.renaming && !state.choices.includes(view.renaming.choice)) view.renaming = null;
    const picked = new Set([...view.picked].filter((choice) => state.choices.includes(choice)));
    view.picked = picked;
    const gone =
      (view.current === "emptied" && state.emptied.length === 0) ||
      (view.current === "picked" && picked.size < 2) ||
      (typeof view.current === "object" && !state.choices.includes(view.current));
    if (!gone) return ctx.redraw.pane();
    if (view.current === "emptied") return ctx.show("left");
    ctx.show(state.emptied.length > 0 ? "emptied" : (state.choices[0] ?? "left"));
  }

  /** For the Scan's stage, as "Moving files…". */
  const runningText = () => `${WORDS[runningPane].verb} files…`;

  return { node, drawHeader, status, runningText };
}

// One quiet line: what was left out matters only to some.

/** True of every scan, so not worth showing the line for. */
const ALWAYS = [
  "Only files directly in the folder are sorted into folders. Files deeper down are checked for duplicates.",
  "Hidden files and symlinks are left alone.",
];

export function skippedLine({ skipped, noExtension, unreadable }) {
  const lines = [
    noExtension > 0 && `Files without an extension: ${count(noExtension)}. They're checked for duplicates but not sorted.`,
    skipped > 0 && `Protected folders: ${count(skipped)}. Folders the system and your apps need, and your Never-Touch Paths, are left alone.`,
    unreadable.length > 0 && `Unreadable: ${count(unreadable.length)}\n${unreadable.join("\n")}`,
  ].filter(Boolean);
  return lines.length > 0 ? { label: "Some files skipped", detail: [...lines, "", ...ALWAYS].join("\n") } : null;
}
