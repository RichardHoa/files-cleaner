import {
  describeError,
  openSessionFile,
  pathSeparator,
  redoOperations,
  retryOperations,
  revealInFileManager,
  sessionDetails,
  undo,
} from "../../shared/api.js";
import { drawMore, el, fileMenuItems, showStatus } from "../../shared/dom.js";
import {
  count,
  fileName,
  folderLabel,
  formatDate,
  formatSize,
  PAGE_SIZE,
  paging,
  plural,
  selectedFile,
  splitPath,
  tickState,
  toggleAll,
  trashPlace,
  visibleFiles,
} from "../../shared/format.js";
import { showMenu, withShortcut } from "../../shared/menus.js";
import { describeSummary, describeWarning, showRunProgress, warningBlock } from "../../shared/outcomes.js";

const GROUP_COUNTS = {
  moved: (n) => `${count(n)} moved`,
  trashed: (n) => `${count(n)} trashed`,
  undone: (n) => `${count(n)} undone`,
  attention: (n) => `${count(n)} ${n === 1 ? "needs" : "need"} attention`,
};

const ACTIONS = {
  undo: {
    many: (n) => `Undo ${plural(n, "file")}`,
    single: "Undo",
    busy: "Undoing…",
    done: "undone",
    progress: "Undoing",
    call: (sessionId, ids, onProgress) => undo(sessionId, ids, onProgress),
  },
  redo: {
    many: (n) => `Move ${plural(n, "file")} again`,
    single: "Move again",
    busy: "Moving…",
    done: "moved again",
    progress: "Moving",
    call: (sessionId, ids, onProgress) => redoOperations(sessionId, ids, onProgress),
  },
  retry: {
    many: (n) => `Try ${plural(n, "file")} again`,
    single: "Try again",
    busy: "Trying again…",
    done: "done",
    progress: "Retrying",
    call: (sessionId, ids, onProgress) => retryOperations(sessionId, ids, onProgress),
  },
};

const actionOf = (op) => ACTIONS[actionFor(op)] ?? null;

/** Every file in a group that has an action has the same one. */
const groupActionName = (group) => group.operations.map(actionFor).find(Boolean) ?? null;

const groupAction = (group) => ACTIONS[groupActionName(group)] ?? null;

const SORT_NAMES = { size: "biggest first", name: "by name", folder: "by folder" };

export function render(root, nav, sessionId, from, result) {
  const fromHistory = from?.page != null;
  const back = el("button", { type: "button" }, "Back");
  back.addEventListener("click", () => (fromHistory ? nav.history(from.page) : nav.home()));
  const status = el("p", { className: "status" });
  const content = el("div");
  root.append(el("div", { className: "actions" }, back), content);

  // Kept when the Session is drawn again after an action.
  const view = { group: null, query: "", sort: "size", limit: PAGE_SIZE, selectedId: null };
  let last = null;

  async function load(actionResult) {
    last = actionResult;
    let details;
    try {
      details = await sessionDetails(sessionId);
    } catch (error) {
      content.replaceChildren(el("p", { className: "status error" }, describeError(error)));
      return;
    }
    draw(details);
    showStatus(status, last ? `${last.tooLate ? "Too late to cancel · " : ""}${describeSummary(last.summary, last.done)}` : "");
  }

  async function act(label, call, action) {
    const enabled = [...root.querySelectorAll("button, input, select")].filter((c) => !c.disabled);
    for (const control of enabled) control.disabled = true;
    showStatus(status, label);
    let result;
    try {
      result = await call(showRunProgress(status, { verb: ACTIONS[action].progress, of: (n) => plural(n, "item") }));
    } catch (error) {
      for (const control of enabled) control.disabled = false;
      showStatus(status, describeError(error), true);
      return;
    }
    await load({ summary: result, action, done: ACTIONS[action].done });
    // The drawn controls are new; this brings back the ones outside them, like Back.
    for (const control of enabled) control.disabled = false;
  }

  function draw({ info, operations }) {
    const rootName = splitPath(info.scanRoot, pathSeparator).name;
    const groups = groupByState(operations);
    let group = groups.find((g) => g.group === view.group) ?? groups[0];
    view.group = group?.group ?? null;
    let ticked = new Set();

    const header = el(
      "header",
      { className: "plan-head" },
      el(
        "div",
        {},
        el("h1", {}, sessionHeading(operations, info.status)),
        el("p", { className: "session-meta" }, `${formatDate(info.startedAt)} · `, el("span", { title: info.scanRoot }, rootName)),
        el("p", { className: "lead session-lead" }, sessionLead(operations, pathSeparator)),
      ),
    );

    const warningText = last && describeWarning(last.summary, { action: last.action, done: last.done, separator: pathSeparator });
    const warning = warningText ? warningBlock(warningText, () => showLeft()) : "";

    if (!group) {
      content.replaceChildren(header, status, warning, el("p", { className: "muted" }, "This Session has no files."));
      return;
    }

    const line = (...parts) => el("span", { className: "plan-card-line" }, ...parts);
    const muted = (text) => el("span", { className: "muted" }, text);
    const sizeOf = (ops) => formatSize(ops.reduce((sum, op) => sum + op.size, 0));
    function cardText({ group: name, operations: ops }) {
      if (name !== "attention") return [line(el("strong", {}, GROUP_COUNTS[name](ops.length)), muted(" · "), sizeOf(ops))];
      const [n, ...rest] = GROUP_COUNTS.attention(ops.length).split(" ");
      return [line(el("strong", {}, el("span", { className: "session-attention" }, n), ` ${rest.join(" ")}`))];
    }
    const cards = groups.map((g) => {
      const pick = el("button", { type: "button", className: "plan-card-pick" }, ...cardText(g));
      const node = el("div", { className: "plan-card session-card" }, pick);
      pick.addEventListener("click", () => {
        if (group === g) return;
        group = g;
        view.group = g.group;
        view.limit = PAGE_SIZE;
        view.selectedId = null;
        ticked = new Set();
        drawCards();
        drawList();
      });
      return { g, node, pick };
    });
    const drawCards = () => {
      for (const { g, node, pick } of cards) {
        node.classList.toggle("current", g === group);
        pick.ariaPressed = String(g === group);
      }
    };

    const search = el("input", {
      type: "search",
      className: "search",
      placeholder: "Search file names or folders",
      ariaLabel: "Search",
      value: view.query,
    });
    const sort = el(
      "select",
      { ariaLabel: "Sort" },
      el("option", { value: "size" }, "Biggest first"),
      el("option", { value: "name" }, "Name"),
      el("option", { value: "folder" }, "Folder"),
    );
    sort.value = view.sort;
    for (const [control, key] of [
      [search, "query"],
      [sort, "sort"],
    ]) {
      control.addEventListener(control === search ? "input" : "change", () => {
        view[key] = control.value;
        view.limit = PAGE_SIZE;
        drawList();
        // A file the search now hides is unticked, so the action never takes files out of sight.
        const matching = new Set(files.map((op) => op.id));
        ticked = new Set([...ticked].filter((id) => matching.has(id)));
        drawTicks();
      });
    }
    const selectAll = el("input", { type: "checkbox", ariaLabel: "Select every file" });
    selectAll.addEventListener("change", () => {
      ticked = toggleAll(tickable(), ticked);
      drawTicks();
    });
    const selectAllLabel = el("label", { className: "plan-include" }, selectAll, "Select all");

    const listHeading = el("h2", {});
    const list = el("ul", { className: "plan-files session-files", ariaLabel: "Files" });
    const more = el("div", { className: "plan-more" });
    const run = el("button", { type: "button", className: "primary" });
    // In the header, as the Review screen puts its Run.
    const toolbar = el("div", { className: "actions session-toolbar", role: "toolbar", ariaLabel: "Selected files" }, run);
    header.append(toolbar);
    const pane = el("aside", { className: "plan-pane", ariaLabel: "Selected file" });
    let files = []; // the group's files that match the search
    const tickable = () => files.filter(actionOf).map((op) => op.id);
    let rows = []; // [{ op, row, box, target }] for the files on screen; `target` takes focus

    /** The ticked files, or else the one in the pane, as Finder acts on the selected row. */
    const targets = () => {
      if (ticked.size) return [...ticked];
      const current = rows.find((r) => r.op.id === view.selectedId)?.op;
      return current && actionOf(current) ? [current.id] : [];
    };
    const actOn = (ids) => {
      const action = groupAction(group);
      if (action && ids.length) act(action.busy, (onProgress) => action.call(sessionId, ids, onProgress), groupActionName(group));
    };
    run.addEventListener("click", () => actOn(targets()));
    const showError = (error) => showStatus(status, describeError(error), true);

    const select = (op) => {
      view.selectedId = op.id;
      for (const r of rows) {
        const current = r.op === op;
        r.row.classList.toggle("selected", current);
        r.row.ariaCurrent = current ? "true" : null;
      }
      drawPane(op);
      drawToolbar();
    };

    function fileRow(op, index) {
      const action = actionOf(op);
      const box = action ? el("input", { type: "checkbox", ariaLabel: `Select ${fileName(op)}` }) : null;
      const folder = folderLabel(op, rootName);
      const row = el(
        "li",
        { className: "plan-file" },
        el("span", { className: "plan-file-name", title: fileName(op) }, fileName(op)),
        // Wrapped in left-to-right marks so the right-to-left box keeps the folder's end, not its slashes.
        el(
          "span",
          { className: "plan-file-folder path", id: `session-folder-${index}`, title: [info.scanRoot, ...op.relativePath.slice(0, -1)].join(pathSeparator) },
          `‎${folder}‎`,
        ),
        el("span", { className: "plan-file-size", id: `session-size-${index}` }, formatSize(op.size)),
        // A file with no tick box in a list that has them keeps its place in the box's column.
        box ?? (groupAction(group) ? el("span") : ""),
      );
      // A file with no tick box, such as one stopped part-way, takes focus itself.
      const target = box ?? row;
      if (box) {
        // Read after the name when the box gets focus, which is how a row is selected from the keyboard.
        box.setAttribute("aria-describedby", `session-folder-${index} session-size-${index}`);
        box.addEventListener("change", () => {
          ticked = new Set(ticked);
          if (box.checked) ticked.add(op.id);
          else ticked.delete(op.id);
          drawTicks();
        });
      } else row.tabIndex = 0;
      target.addEventListener("focus", () => select(op));
      // WebKit doesn't focus a tick box when it is clicked, so a click selects the row itself.
      row.addEventListener("click", (event) => {
        select(op);
        if (event.target !== box) target.focus();
      });
      const path = whereNow(op);
      const openIt = () => openSessionFile(sessionId, op.id).catch(showError);
      row.addEventListener("dblclick", (event) => {
        if (path && event.target !== box) openIt();
      });
      row.addEventListener("contextmenu", (event) => {
        event.preventDefault();
        // As in Finder, a right-click outside the ticked files acts on that file alone.
        if (!ticked.has(op.id) && ticked.size) {
          ticked = new Set();
          drawTicks();
        }
        select(op);
        const ids = targets();
        const items = action && ids.length ? [{ label: action.many(ids.length), action: () => actOn(ids) }] : [];
        if (path || items.length) showMenu(fileMenuItems(path ? [path] : [], items, path ? openIt : null, showError));
      });
      return { op, row, box, target };
    }

    // ↑ and ↓ move between files; Space ticks the focused one (it is a tick box). ⌘⌫ isn't in the
    // menu bar here, where it would read "Trash".
    list.addEventListener("keydown", (event) => {
      if ((event.key === "Backspace" && event.metaKey) || event.key === "Delete") {
        if (groupActionName(group) !== "undo") return;
        event.preventDefault();
        actOn(targets());
        return;
      }
      const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
      const at = rows.findIndex((r) => r.target === event.target);
      if (!step || at === -1) return;
      event.preventDefault();
      rows[Math.min(rows.length - 1, Math.max(0, at + step))]?.target.focus();
    });

    function drawList() {
      const action = groupAction(group);
      listHeading.textContent = `${GROUP_COUNTS[group.group](group.operations.length)}, ${SORT_NAMES[view.sort]}`;
      files = visibleFiles(group.operations, view);
      const { shown } = paging(files.length, view.limit);
      const focused = rows.find((r) => r.target === document.activeElement)?.op.id;
      rows = files.slice(0, shown).map(fileRow);
      list.classList.toggle("no-ticks", !action);
      list.replaceChildren(...(rows.length ? rows.map((r) => r.row) : [el("li", { className: "plan-none" }, "No files match.")]));
      drawMore(more, files.length, shown, (limit) => {
        view.limit = limit;
        drawList();
      });
      selectAllLabel.hidden = !action;
      drawTicks();

      const current = selectedFile(
        rows.map((r) => r.op),
        view.selectedId,
      );
      pane.hidden = !current;
      if (current) select(current);
      rows.find((r) => r.op.id === focused)?.target.focus();
    }

    function drawTicks() {
      for (const { op, box } of rows) if (box) box.checked = ticked.has(op.id);
      const ids = tickable();
      const state = tickState(ids, ticked);
      selectAll.checked = ids.length > 0 && state === "all";
      selectAll.indeterminate = state === "some";
      selectAll.disabled = ids.length === 0;
      drawToolbar();
    }

    function drawToolbar() {
      const action = groupAction(group);
      toolbar.hidden = !action;
      if (!action) return;
      const n = targets().length;
      run.textContent = n ? action.many(n) : action.single;
      run.disabled = n === 0;
      run.title = groupActionName(group) === "undo" ? withShortcut(run.textContent, "undo") : "";
    }

    function drawPane(op) {
      const path = whereNow(op);
      const reveal = el("button", { type: "button" }, "Show in folder");
      reveal.addEventListener("click", () => revealInFileManager(path).catch(showError));
      const [lead, rest] = paneSentence(op, info.scanRoot, pathSeparator);
      pane.replaceChildren(
        el("h3", { className: "plan-pane-name" }, fileName(op)),
        el("p", {}, el("strong", {}, lead), rest),
        el("p", { className: "muted" }, formatSize(op.size)),
        path ? el("div", { className: "actions" }, reveal) : "",
      );
    }

    /** For the warning's "Show which files". */
    function showLeft() {
      const left = new Set(["unrecoverable", "failed", "skipped"].flatMap((kind) => last.summary[kind].map((o) => o.operationId)));
      const g = groups.find((candidate) => candidate.operations.some((op) => left.has(op.id)));
      if (!g) return;
      group = g;
      view.group = g.group;
      view.query = search.value = "";
      ticked = new Set();
      const files = visibleFiles(g.operations, view);
      const at = files.findIndex((op) => left.has(op.id));
      view.selectedId = files[at].id;
      view.limit = Math.max(PAGE_SIZE, at + 1);
      drawCards();
      drawList();
      listSection.scrollIntoView({ behavior: "smooth", block: "start" });
    }

    const listSection = el(
      "section",
      { className: "plan-list" },
      listHeading,
      el("div", { className: "filters" }, search, sort, selectAllLabel),
      list,
      more,
    );
    content.replaceChildren(
      header,
      status,
      warning,
      el("div", { className: "plan-cards" }, ...cards.map((c) => c.node)),
      el("div", { className: "plan-split" }, listSection, pane),
    );
    drawCards();
    drawList();
  }

  load(result);
}

// Groups by where files are now, not by what the Session did, since Undo and Redo change that.


const GROUP_OF = {
  done: "moved",
  undone: "undone",
  skipped: "attention",
  failed: "attention",
  unrecoverable: "attention",
  started: "attention",
};

const GROUPS = ["moved", "trashed", "undone", "attention"];

/** An older Session's Trash went to a folder, so it counts as moved. */
const toSystemTrash = (op) => op.kind === "trash" && op.inSystemTrash;

const groupOf = (op) => (GROUP_OF[op.state] === "moved" && toSystemTrash(op) ? "trashed" : GROUP_OF[op.state]);

/** None for one stopped part-way: the Journal can't say whether its file moved. */
export function actionFor(op) {
  return { done: "undo", undone: "redo", skipped: "retry", failed: "retry" }[op.state] ?? null;
}

/** Null in the System Trash, which is the OS's to show, or once it's gone. */
export function whereNow(op) {
  if (op.state === "done") return op.inSystemTrash ? null : op.destination;
  return op.state === "unrecoverable" ? null : op.source;
}

export function groupByState(operations) {
  return GROUPS.map((group) => ({ group, operations: operations.filter((op) => groupOf(op) === group) })).filter(
    (g) => g.operations.length > 0,
  );
}

/** Only until the System Trash is emptied, if any went there. */
export function sessionLead(operations, separator) {
  return operations.some((op) => op.inSystemTrash) ? `Undo anytime until the ${trashPlace(separator)} is emptied` : "Undo anytime";
}

/** One that stopped part-way counts every Operation it started. */
export function sessionHeading(operations, status) {
  const carriedOut = operations.filter((op) => ["done", "undone", "unrecoverable"].includes(op.state)).length;
  const undone = operations.filter((op) => op.state === "undone").length;
  const files = (n) => plural(n, "file");
  switch (status) {
    case "undone":
      return `All ${files(carriedOut)} ${carriedOut === 1 ? "is" : "are"} back`;
    case "partlyUndone":
      return `${count(undone)} of ${files(carriedOut)} undone`;
    case "crashed":
      return `Stopped after ${count(carriedOut)} of ${files(operations.length)}`;
    default: {
      const done = operations.filter((op) => ["done", "undone", "unrecoverable"].includes(op.state));
      const trashed = done.filter(toSystemTrash).length;
      const folders = done.filter((op) => op.kind === "createFolder").length;
      const moved = carriedOut - trashed - folders;
      const parts = [moved && `${count(moved)} moved`, trashed && `${count(trashed)} trashed`, folders && `${plural(folders, "folder")} created`];
      return parts.filter(Boolean).join(", ") || "Nothing done";
    }
  }
}

const ATTENTION_LEADS = {
  skipped: "Skipped",
  failed: "Failed",
  unrecoverable: "Couldn't be recovered",
  started: "Stopped before this file finished",
};

/**
 * Where the file is and why, as a bold lead and the rest, so the reader never has to match a bare
 * "In the Trash." to a Reason shown apart from it.
 */
export function paneSentence(op, scanRoot, separator) {
  const rootName = splitPath(scanRoot, separator).name;
  const note = op.note;
  switch (GROUP_OF[op.state]) {
    case "moved": {
      const [lead, why] = movedSentence(op, scanRoot, separator);
      return [lead, `${why}.${note ? ` Not undone: ${note}` : ""}`];
    }
    case "undone": {
      if (op.kind === "createFolder") return ["Removed again", note ? `. Not moved again: ${note}` : "."];
      const had = hadBeen(op.reason);
      return [`Back in ${folderLabel(op, rootName)}`, `.${had ? ` ${had}.` : ""}${note ? ` Not moved again: ${note}` : ""}`];
    }
    default:
      return [ATTENTION_LEADS[op.state], note ? `: ${note}` : "."];
  }
}

function movedSentence(op, scanRoot, separator) {
  if (op.kind === "createFolder") return ["Created by this Session", ""];
  const { reason } = op;
  // An older Session's Trash went to a folder, which is named like any other.
  if (op.kind === "trash" && !op.inSystemTrash) return [`Moved to ${splitPath(op.destination, separator).parent}`, ""];
  if (op.kind === "move") {
    if (reason?.type === "suggestedFolder") return [`Moved into ${reason.folder}`, ", a folder you approved on Review"];
    return [`Moved to ${splitPath(op.destination, separator).parent}`, ""];
  }
  const lead = `Moved to the ${trashPlace(separator)}`;
  switch (reason?.type) {
    case "duplicate":
      if (!reason.kept) return [lead, `. All copies of this file were sent to the ${trashPlace(separator)}; none were kept`];
      return [lead, ` because it's an exact copy of ${keptCopyPhrase(reason.kept, op.keptCopy, scanRoot, separator)}`];
    case "emptiedFolder":
      return [lead, " because everything inside it was moved out"];
    default:
      return [lead, ""];
  }
}

/** Names the kept copy where it is now, which a later Session may have changed. */
function keptCopyPhrase(kept, now, scanRoot, separator) {
  if (now?.state === "inTrash") return `${kept.at(-1)}, which was kept but is now in the ${trashPlace(separator)}`;
  if (now?.state !== "at") return `${kept.at(-1)}, which was kept`;
  const { name, parent } = splitPath(now.path, separator);
  const below = parent === scanRoot ? "" : parent.startsWith(scanRoot + separator) ? parent.slice(scanRoot.length + 1).split(separator).join("/") : parent;
  return below ? `${name} in ${below}, which was kept` : `${name}, which was kept`;
}

/** Past tense, so an undone file's history still reads. Null for a Session from before Reasons. */
function hadBeen(reason) {
  switch (reason?.type) {
    case "duplicate":
      return reason.kept ? `It had been trashed as an exact copy of ${reason.kept.at(-1)}` : "It had been trashed with every other copy";
    case "suggestedFolder":
      return `It had been moved into ${reason.folder}`;
    case "emptiedFolder":
      return "It had been trashed once everything inside it was moved out";
    default:
      return null;
  }
}
