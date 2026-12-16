// Read in the background, as it is slow; the Rules' folders need no reading, so they show at once.
// A long read asks first, and only one Scan reads at a time.
import {
  analyseLooseFiles,
  askToStart,
  cancelAnalysis,
  describeError,
  filesToRead,
  groupingModelsStatus,
  loadConfig,
  notifyInBackground,
  readingPace,
  ruleFolders,
  saveReadingPace,
  whileRunning,
} from "../../shared/api.js";
import { el, progressBar, showStatus } from "../../shared/dom.js";
import { count, plural } from "../../shared/format.js";
import { groupingModelsPanel, thisComputer } from "../../shared/models-panel.js";
import { warningBlock } from "../../shared/outcomes.js";
import { foldersNote } from "./folder-panes.js";
import { inSidebarOrder } from "./review-choices.js";

const WAIT_TEXT = "This takes a while. Feel free to switch apps.";
const COMPUTER = thisComputer();
// In ms. Long enough for a step that is over at once not to show at all.
const BRIEF_WAIT = 400;

const describeAnalysisProgress = ({ finished, total, current, phase }) =>
  ({
    checking: () => `Checking which files were read before: ${count(finished)} of ${count(total)}…\n${current}`,
    loading: () => `Reading 0 of ${plural(total, "file")}…\nLoading the grouping models…`,
    reading: () => `Reading ${count(finished)} of ${plural(total, "file")}…\n${current}`,
    placing: () => `Finding folders for files left out: ${count(finished)} of ${count(total)}…\n${current}`,
  })[phase]();

// Two readings would load the Grouping Models twice, and each would take longer than waiting (ADR 0015).
const line = [];

/** `turn` resolves on this one's turn, or once it has left the line. */
function joinLine() {
  let entry;
  const turn = new Promise((resolve) => (entry = { resolve }));
  line.push(entry);
  if (line.length === 1) entry.resolve();
  return {
    turn,
    waiting: () => line.indexOf(entry) > 0,
    leave() {
      const index = line.indexOf(entry);
      if (index < 0) return;
      line.splice(index, 1);
      entry.resolve();
      if (index === 0) line[0]?.resolve();
    },
  };
}

/** Rounded roughly: it is only a guess. */
function roughTime(seconds) {
  const minutes = Math.max(1, Math.round(seconds / 60));
  return minutes < 90 ? `${minutes} min` : `${Math.round(minutes / 60)} h`;
}

/** Counts down by itself each second, as progress only comes once per file. */
function estimateLine() {
  const node = el("div", { className: "reading-estimate muted" });
  const started = performance.now();
  const elapsed = () => (performance.now() - started) / 1000;
  let average = null;
  // The last pass is already counted within the time per file.
  let reading = null;
  const draw = () => {
    const lines = reading?.total > 0 ? describeEstimate({ average, total: reading.total, finished: reading.finished, elapsed: elapsed() }, COMPUTER) : [];
    node.replaceChildren(...lines.map((line) => el("p", {}, line)));
  };
  readingPace()
    .then((pace) => {
      average = pace;
      draw();
    })
    // No history to go by: the estimate starts from the first guess.
    .catch(() => {});
  const ticking = setInterval(draw, 1000);
  return {
    node,
    update(progress) {
      if (progress.phase === "loading" || progress.phase === "reading") reading = progress;
      draw();
    },
    save() {
      const files = reading?.total ?? 0;
      // Not saved, the next estimate is only less close.
      if (files > 0) saveReadingPace(updatedAverage(average, { seconds: elapsed(), files })).catch(() => {});
    },
    stop: () => clearInterval(ticking),
  };
}

export function reading(ctx) {
  const { state, view } = ctx;
  const footer = el("div");
  let waiting = [el("h2", {}, "Suggested Folders"), el("p", { className: "pane-note muted" }, foldersNote(ctx.rootName)), el("p", { className: "status" }, "Reading the files…")];
  // Stop reading ends the Suggested Folders: the files aren't sorted at all, not even without reading.
  let reading = false;
  let stopping = false;
  // Its place while waiting for another Scan's reading to end.
  let queued = null;
  let progressText = "Reading…";
  let readProgress = null;
  // The Scan has ended: nothing is shown or sent any more.
  let abandoned = false;

  function stop() {
    stopping = true;
    ctx.redraw.header();
    if (queued) return queued.leave();
    cancelAnalysis(ctx.scanRoot).catch((error) => showStatus(ctx.sessions.status, describeError(error), true));
  }

  ctx.scan.onAbandon(() => {
    abandoned = true;
    if (queued) queued.leave();
    else if (reading) cancelAnalysis(ctx.scanRoot).catch(() => {});
  });

  /** Null once nothing is read. */
  function stage() {
    if (queued?.waiting()) return { stage: "waiting", text: "Waiting to read…" };
    return reading ? { stage: "reading", text: progressText, progress: readProgress } : null;
  }

  /** True if the reading was stopped, which leaves the files unsorted until reading starts again. */
  function stopped() {
    if (!stopping) return false;
    stopping = false;
    ctx.sidebar.showProgress("");
    const read = el("button", { type: "button", className: "primary" }, "Start reading");
    read.addEventListener("click", analyse);
    waitFor("stopped", [el("p", { className: "status" }, "Reading stopped. No folders suggested."), el("div", { className: "actions" }, read)]);
    return true;
  }

  // Counts every change of the pane, so a brief wait shown late doesn't cover what came after it.
  let paneChanges = 0;

  function waitFor(phase, nodes) {
    paneChanges++;
    state.waitFor(phase);
    if (phase !== "reading") ctx.sidebar.showProgress("");
    waiting = [el("h2", {}, "Suggested Folders"), el("p", { className: "pane-note muted" }, foldersNote(ctx.rootName)), ...nodes];
    ctx.redraw.section("folders");
  }

  /**
   * With every file read before, these steps are over at once, and showing each would flash the
   * pane on its way to the folders. Coming from another pane (the models panel, Start reading), it
   * must change at once.
   */
  function waitBriefly(phase, nodes) {
    if (state.phase !== "reading") return waitFor(phase, nodes);
    const change = ++paneChanges;
    setTimeout(() => {
      if (paneChanges === change && !abandoned) waitFor(phase, nodes);
    }, BRIEF_WAIT);
  }

  /** In the background, so the rest of the Plan can be reviewed meanwhile. */
  async function analyse() {
    const place = joinLine();
    reading = true;
    progressText = "Reading…";
    readProgress = null;
    if (place.waiting()) {
      queued = place;
      waitFor("reading", [el("p", { className: "status" }, "Waiting to read…")]);
      ctx.reportStage();
      // Counted as running, so Forget all files waits for it.
      await whileRunning(place.turn);
      queued = null;
    }
    if (abandoned || stopping) {
      place.leave();
      reading = false;
      if (!abandoned) stopped();
      return;
    }
    const progress = el("p", { className: "status" }, "Reading the files…");
    const bar = progressBar();
    const estimate = estimateLine();
    waitBriefly("reading", [progress, bar.node, estimate.node, el("p", { className: "note" }, WAIT_TEXT)]);
    try {
      // Not shown, the Rules' folders come with the rest.
      const ruled = await ruleFolders(ctx.scanRoot).catch(() => null);
      if (ruled?.folders.length > 0 && !stopping) {
        state.showRuled(ruled);
        showFolders(state.choices);
      }
      // A Stop sent before the reading began can't reach it, so it is sent again once it has.
      let stopResent = false;
      const analysis = await analyseLooseFiles(ctx.scanRoot, (update) => {
        if ((stopping || abandoned) && !stopResent) {
          stopResent = true;
          cancelAnalysis(ctx.scanRoot).catch(() => {});
        }
        if (stopping || abandoned) return;
        if (update.phase === "reading") {
          progressText = `Reading ${count(update.finished)} of ${count(update.total)}`;
          readProgress = update.total > 0 ? { finished: update.finished, total: update.total } : null;
        }
        ctx.reportStage();
        showStatus(progress, describeAnalysisProgress(update));
        // Nothing is read while the models load, so there is nothing to measure.
        bar.set(update.finished, update.phase === "loading" ? 0 : update.total);
        estimate.update(update);
        ctx.sidebar.showProgress(update.phase === "reading" && update.total > 0 ? `${Math.floor((100 * update.finished) / update.total)}%` : "");
      });
      reading = false;
      // It may have finished before the Stop reached it.
      if (abandoned || stopped()) return;
      estimate.save();
      notifyInBackground(`Folders are ready for ${ctx.rootName}`).catch(() => {});
      ready(analysis);
    } catch (error) {
      reading = false;
      if (abandoned || stopped()) return;
      notifyInBackground(`Couldn't finish reading ${ctx.rootName}`).catch(() => {});
      waitFor("failed", [warningBlock(describeError(error))]);
    } finally {
      estimate.stop();
      place.leave();
    }
  }

  function showFolders(added) {
    paneChanges++;
    if (view.current === "folders") ctx.show(added[0] ?? inSidebarOrder(state.choices)[0] ?? "left");
    // The Rules' folders may be shown already, and the rest of the reading can add to this one.
    else if (view.current?.kind === "existing" && !state.existingFolders().includes(view.current)) ctx.show("left");
    else ctx.redraw.all();
  }

  /** Choices made on copies while reading must survive. */
  function ready(analysis) {
    const added = state.ready(analysis.grouping);
    if (analysis.device) footer.replaceChildren(el("p", { className: "note" }, `Files read on ${analysis.device}.`));
    showFolders(added);
  }

  /** Over 5 minutes of reading should be the user's own decision. */
  async function readOrAsk() {
    reading = true;
    waitBriefly("reading", [el("p", { className: "status" }, "Checking which files were read before…")]);
    let toRead;
    let average;
    // Both while `reading`, so a Stop meanwhile doesn't leave the reading to start.
    try {
      ({ toRead, average } = await readingLoad(ctx.scanRoot));
    } catch (error) {
      reading = false;
      if (stopped()) return;
      return waitFor("failed", [warningBlock(describeError(error))]);
    }
    reading = false;
    if (stopped()) return;
    if (!readingNeedsAsking({ average, toRead })) return analyse();
    waitFor("ask", []);
    const time = roughTime(readingTime({ average, toRead }));
    const start = await askToStart(`Suggest folders for ${ctx.rootName}?`, `Reads inside each file, on this ${COMPUTER} only, to group them by topic.\n\nAbout ${time}. You can keep using the app.`).catch(() => false);
    if (abandoned) return;
    if (start) analyse();
    else groupWithoutReading();
  }

  async function groupWithoutReading() {
    // Its Scan Root may be scanned again by now, and the new Scan's reading must be left alone.
    if (abandoned) return;
    waitFor("reading", [el("p", { className: "status" }, "Sorting the files…")]);
    try {
      ready(await analyseLooseFiles(ctx.scanRoot, () => {}, { read: false }));
    } catch (error) {
      return waitFor("failed", [warningBlock(describeError(error))]);
    }
    // Counted again, as the files read before a Stop aren't read twice.
    const seconds = await readingLoad(ctx.scanRoot)
      .then(readingTime)
      .catch(() => null);
    const read = el("button", { type: "button", className: "primary" }, seconds == null ? "Start reading" : `Start reading (about ${roughTime(seconds)})`);
    read.addEventListener("click", () => {
      footer.replaceChildren();
      analyse();
    });
    footer.replaceChildren(el("p", { className: "note" }, "Grouped by file type, name and date. ", read));
  }

  /** Without the models, Rules alone can still sort files. */
  async function start() {
    try {
      const models = await groupingModelsStatus();
      if (models.state === "installed") readOrAsk();
      else if ((await loadConfig()).config.rules.some((rule) => rule.enabled)) {
        // Nothing is read: the Rules' folders come back at once.
        ready(await analyseLooseFiles(ctx.scanRoot, () => {}));
        footer.replaceChildren(el("p", { className: "note" }, "Sorted by your Rules only."));
      } else {
        waitFor("offer", [groupingModelsPanel(readOrAsk)]);
      }
    } catch (error) {
      waitFor("failed", [el("p", { className: "status error" }, describeError(error))]);
    }
  }

  return { waiting: () => waiting, footer, start, stop, stage, stoppable: () => reading, stopping: () => stopping };
}

// Seconds per file is a run's whole time over the files it read, so loading the models and the last
// pass count too.

const FIRST_GUESS = 4;
/** In files. Before this many, this run's own pace isn't blended in. */
const SETTLED = 5;
const LONG_READ = 5 * 60;

/**
 * The stored average weighs as much as the first few files, so the estimate doesn't jump. It
 * counts down past the last file, to when the folders are shown.
 */
export function readingEstimate({ average, total, finished, elapsed }) {
  const stored = average ?? FIRST_GUESS;
  const perFile = finished < SETTLED ? stored : (stored * SETTLED + elapsed) / (SETTLED + finished);
  return { perFile, left: Math.max(0, perFile * total - elapsed) };
}

async function readingLoad(scanRoot) {
  // No history to go by: the first guess.
  return { toRead: await filesToRead(scanRoot), average: await readingPace().catch(() => null) };
}

export function readingTime({ average, toRead }) {
  return (average ?? FIRST_GUESS) * toRead;
}

export function readingNeedsAsking({ average, toRead }) {
  return readingTime({ average, toRead }) > LONG_READ;
}

/** Each run counts for half, so the average follows this computer as it changes. */
export function updatedAverage(average, { seconds, files }) {
  if (files === 0) return average;
  const pace = seconds / files;
  return average == null ? pace : (average + pace) / 2;
}

/** Two lines: how long, then why that guess. */
export function describeEstimate({ average, total, finished, elapsed }, computer) {
  const { perFile, left } = readingEstimate({ average, total, finished, elapsed });
  const leftMinutes = Math.round(left / 60);
  const remaining = leftMinutes < 1 ? "Less than a minute left" : `About ${leftMinutes} min left`;
  const spentMinutes = Math.floor(elapsed / 60);
  const spent = spentMinutes < 1 ? "under a minute so far" : `${spentMinutes} min so far`;
  const basis =
    finished >= SETTLED
      ? average == null
        ? "based on this read so far"
        : "based on this read and your past ones"
      : average == null
        ? `first read on this ${computer}, so this is a rough guess`
        : `based on your past reads on this ${computer}`;
  return [`${remaining} · ${spent}`, `About ${Math.max(1, Math.round(perFile))} s per file · ${basis}`];
}
