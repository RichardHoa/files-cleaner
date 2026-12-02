import { cancelRun, newRunId, pathSeparator } from "./api.js";
import { el, showStatus, showWarning } from "./dom.js";
import { addSample, count, plural, splitPath, timeLeft, trashPlace } from "./format.js";

/** Failed and unrecoverable show only if any. */
export function describeSummary(summary, done) {
  const parts = [`${plural(summary.done.length, "file")} ${done}`, `${summary.skipped.length} skipped`];
  if (summary.failed.length > 0) parts.push(`${summary.failed.length} failed`);
  if (summary.unrecoverable.length > 0) parts.push(`${summary.unrecoverable.length} unrecoverable`);
  return parts.join(" · ");
}

/** With no Session kept, this is the only place the user learns why. */
export function describeNothingDone(summary, done, separator) {
  const first = [...summary.skipped, ...summary.failed, ...summary.unrecoverable][0];
  // Worded as the warning words it.
  if (first?.noteKind) return `Nothing was ${done}. ${describeWarning(summary, { action: "run", done, separator })}`;
  const why = first ? ` ${splitPath(first.source, separator).name}: ${first.note}` : "";
  return `Nothing was ${done}.${why}`;
}

const ACTION_NAMES = {
  run: { name: "The Run", since: "since the scan" },
  retry: { name: "Trying again", since: "since the scan" },
  undo: { name: "Undo", since: "since it was trashed" },
  redo: { name: "Redo", since: "since it was undone" },
};

/** The gravest first. `noteKind` tells the System Trash cases apart. */
export function describeWarning(summary, { action, done, separator }) {
  const notDone = [...summary.unrecoverable, ...summary.failed, ...summary.skipped];
  if (notDone.length === 0) return null;
  const trash = trashPlace(separator);
  const of = (kind) => notDone.filter((outcome) => outcome.noteKind === kind).length;
  const they = (n, one, many) => (n === 1 ? one : many);
  const { name, since } = ACTION_NAMES[action];
  const sentences = [];

  const gone = of("goneFromTrash");
  if (gone) {
    sentences.push(
      `${plural(gone, "file")} can't be brought back: ${they(gone, "it was", "they were")} emptied from the ${trash}, so ${they(gone, "it's", "they're")} gone for good.`,
    );
  }
  const refused = of("trashRefused");
  if (refused) {
    sentences.push(
      `${plural(refused, "file")} couldn't go to the ${trash} (on a drive with no ${trash} or a network folder, for example), so ${they(refused, "it stayed where it was", "they stayed where they were")}.`,
    );
  }
  const nameTaken = of("nameTaken");
  const changed = of("changed");
  if (nameTaken || changed) {
    const why = [
      nameTaken && "an item with the same name is in the way",
      changed && `${they(changed, "it", "they")} changed ${since}`,
    ].filter(Boolean);
    sentences.push(`${name} skipped ${plural(nameTaken + changed, "file")} because ${why.join(", or ")}.`);
  }
  const others = notDone.filter((outcome) => !outcome.noteKind);
  if (others.length === 1 && sentences.length === 0) {
    const [other] = others;
    sentences.push(`${splitPath(other.source, separator).name} wasn't ${done}${other.note ? `: ${other.note}` : ""}.`);
  } else if (others.length) {
    const files = sentences.length ? plural(others.length, "other file") : plural(others.length, "file");
    sentences.push(`${files} ${they(others.length, "wasn't", "weren't")} ${done}. Each says why.`);
  }
  return sentences.slice(0, 2).join(" ");
}

/** No close button: it goes when the screen does. */
export function warningBlock(text, onShow = null) {
  const node = el("div", { className: "warning-block", role: "alert" }, el("p", {}, text));
  if (onShow) {
    const link = el("button", { type: "button", className: "link" }, "Show which files");
    link.addEventListener("click", onShow);
    node.append(link);
  }
  return node;
}

/** `of` names the total, as in "2,040 copies". */
export function describeRunProgress({ finished, total, phase }, { verb, of }, left = "") {
  const done = phase === "puttingBack" ? `Undoing ${count(finished)} of ${count(total)}` : `${verb} ${count(finished)} of ${of(total)}`;
  return `${done}${left ? ` · ${left}` : ""}`;
}

/** For a Stop that came before its Run started: `cancelRun` can't reach it, so nothing was done. */
export const NOT_STARTED = Object.freeze({ cancelled: true, sessionId: null, done: [], skipped: [], failed: [], unrecoverable: [] });

/**
 * The Stop of a Run started on the Review screen, drawn on its blue button while the Run lasts.
 * No confirm and no shortcut: it only undoes, so a slip costs nothing.
 */
export function runStop() {
  let run = null;
  return {
    /** A Run not yet started must check this itself, as `cancelRun` can't reach it. */
    get asked() {
      return run?.asked ?? false;
    },
    /** For `runPlan`, so the Stop reaches this Run and no other Scan's. */
    get runId() {
      return run.id;
    },
    draw(button) {
      button.replaceChildren(el("span", {}, run.asked ? "Stopping…" : "Stop and undo"));
      button.classList.replace("primary", "stop");
      button.disabled = run.asked;
      button.title = run.asked ? "" : "Every file goes back where it was";
    },
    start() {
      run = { asked: false, id: newRunId() };
    },
    /** `redraw` shows the button's new state. */
    async stop(redraw) {
      const stopped = run;
      stopped.asked = true;
      redraw();
      try {
        await cancelRun(stopped.id);
      } catch {
        if (run !== stopped) return;
        stopped.asked = false;
        redraw();
      }
    },
    finish() {
      run = null;
    },
  };
}

/** A folder the Session made stays only because something in it did, so it isn't counted. */
export const notPutBack = (summary) => [...summary.skipped, ...summary.failed, ...summary.unrecoverable].filter((outcome) => outcome.kind !== "createFolder");

/** `every` names them all, as in "every copy". */
export function showStopped(node, notBack, { every, of }) {
  if (notBack.length === 0) showStatus(node, `Stopped · ${every} is back`);
  else showWarning(node, `Stopped, but ${of(notBack.length)} couldn't be undone. See History.`);
}

/**
 * Two lines that keep their size whatever the path, so a long one can't push the screen about.
 * The path is cut in its middle: the file name always shows.
 */
export function showRunProgress(node, words) {
  let startedAt = Date.now();
  let samples = [];
  let phase = "running";
  return (progress) => {
    // The Undo after a Stop has its own pace.
    if (progress.phase !== phase) {
      phase = progress.phase;
      startedAt = Date.now();
      samples = [];
    }
    samples = addSample(samples, { at: Date.now(), finished: progress.finished });
    const { name, parent } = splitPath(progress.current, pathSeparator);
    const folder = parent && !parent.endsWith(pathSeparator) ? `${parent}${pathSeparator}` : parent;
    showStatus(node, "");
    node.classList.add("progress-line");
    node.append(
      el("span", { className: "progress-line-count" }, describeRunProgress(progress, words, timeLeft(startedAt, samples, progress.total))),
      el(
        "span",
        { className: "path progress-line-path", title: progress.current },
        el("span", { className: "progress-line-folder" }, folder),
        el("span", { className: "progress-line-name" }, name),
      ),
    );
  };
}

export function undoSections(summary, separator) {
  const sections = [...outcomeSection("Unrecoverable", summary.unrecoverable), ...outcomeSection("Skipped by Undo", summary.skipped)];
  const warning = describeWarning(summary, { action: "undo", done: "undone", separator });
  return [
    warning ? warningBlock(warning, () => sections[0]?.scrollIntoView({ behavior: "smooth", block: "start" })) : "",
    el("p", { className: "lead" }, `Undo: ${describeSummary(summary, "restored")}`),
    ...sections,
  ];
}

export function notDoneSections(summary) {
  return [
    ...outcomeSection("Unrecoverable", summary.unrecoverable),
    ...outcomeSection("Failed", summary.failed),
    ...outcomeSection("Skipped", summary.skipped),
  ];
}

function outcomeSection(title, outcomes) {
  if (outcomes.length === 0) return [];
  return [
    el("h2", {}, `${title} (${outcomes.length})`),
    el(
      "ul",
      { className: "outcomes" },
      ...outcomes.map((outcome) =>
        el("li", {}, el("span", { className: "path" }, outcome.source), outcome.note ? el("div", { className: "note" }, outcome.note) : ""),
      ),
    ),
  ];
}
