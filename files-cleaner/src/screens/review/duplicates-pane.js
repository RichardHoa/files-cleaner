// The copies marked Trash are trashed by the header's button, as a Session of their own, so the
// user can free space without waiting for the Suggested Folders.
import { pathSeparator } from "../../shared/api.js";
import { drawMore, el, icon } from "../../shared/dom.js";
import { formatDate, formatSize, trashPlace } from "../../shared/format.js";
import { copiesText, copyFolder, filedCopy } from "./review-choices.js";
import { displayName, fileName } from "./selection.js";

export function duplicatesPane(ctx) {
  const { state, view, pane } = ctx;

  function panel() {
    if (state.duplicates.length === 0) return [el("h2", {}, "Duplicates"), el("p", { className: "note" }, "No duplicates")];
    const shown = Math.min(state.duplicates.length, view.duplicatesShown);
    const more = el("div", { className: "plan-more" });
    drawMore(more, state.duplicates.length, shown, (limit) => {
      view.duplicatesShown = limit;
      ctx.redraw.pane();
    });
    return [
      el("h2", {}, "Duplicates"),
      el("p", { className: "pane-note duplicates-note" }, `Same file in several places. Untick a copy to send it to the ${trashPlace(pathSeparator)}.`),
      el("ul", { className: "duplicate-groups", ariaLabel: "Duplicate Groups" }, ...state.duplicates.slice(0, shown).map(duplicateGroup)),
      more,
    ];
  }

  function duplicateGroup(duplicate) {
    const { group } = duplicate;
    const filed = filedCopy(duplicate);
    const name = fileName(filed ?? group.copies[0].path);
    const namesDiffer = new Set(group.copies.map((copy) => fileName(copy.path))).size > 1;
    return el(
      "li",
      { className: "duplicate-group" },
      el(
        "div",
        { className: "duplicate-group-head" },
        el("span", { className: "duplicate-group-name", title: name }, name),
        filed ? "" : el("span", { className: "duplicate-group-tally warning" }, "No copy kept"),
        el("span", { className: "duplicate-group-size" }, `${formatSize(group.size)} · ${copiesText(group.copies.length)}`),
      ),
      el("ul", { className: "duplicate-copies" }, ...group.copies.map((copy) => duplicateCopy(duplicate, copy, namesDiffer))),
    );
  }

  function duplicateCopy(duplicate, copy, namesDiffer) {
    const kept = duplicate.copies.get(copy.path) === "keep";
    // Only once it really sits in a Suggested Folder, or it would name a move that won't happen.
    const destination = kept ? state.choices.find((choice) => (choice.files.get(copy.path) ?? "trash") !== "trash") : null;
    const folder = copyFolder(copy) || ctx.rootName;
    const moved = state.movedCopies.has(copy.path);
    const keep = el("input", { type: "checkbox", className: "duplicate-copy-keep", checked: kept, disabled: moved, ariaLabel: `Keep the copy in ${folder}` });
    keep.addEventListener("change", () => {
      state.setCopy(duplicate, copy.path, keep.checked ? "keep" : "trash");
      ctx.redraw.pane();
      // The copy's row is drawn again: the focus goes with it.
      pane.querySelector(`[data-path="${CSS.escape(copy.path)}"] .duplicate-copy-keep`)?.focus();
    });
    const row = el(
      "li",
      { className: `duplicate-copy ${kept ? "keep" : "trash"}` },
      el(
        "span",
        { className: "duplicate-copy-where" },
        icon("folder", "duplicate-copy-icon"),
        // "/" is the one character no name can hold, so it alone parts folder from file.
        el("span", { className: "duplicate-copy-folder", title: copy.path }, namesDiffer ? `${folder}/${fileName(copy.path)}` : folder),
        destination
          ? el(
              "span",
              { className: "duplicate-copy-filed", title: "Moved into this Suggested Folder; the other kept copies stay put." },
              icon("move"),
              displayName(destination),
            )
          : "",
      ),
      el("span", { className: "folder-file-date" }, formatDate(copy.modified)),
      // The whole end of the row ticks, so the box needn't be hit exactly.
      el("label", { className: "duplicate-copy-keep-area", title: moved ? "Moved, so it's kept" : kept ? "Kept" : "Goes to the Trash" }, keep),
    );
    return ctx.selection.selectable(row, copy.path);
  }

  return { panel };
}
