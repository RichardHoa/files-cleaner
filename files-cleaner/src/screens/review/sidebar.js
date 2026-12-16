// Reads like Finder's sidebar. Files are dropped on it, but nothing in it is dragged, on purpose.
import { el, icon, showStatus } from "../../shared/dom.js";
import { count, plural } from "../../shared/format.js";
import { showMenu } from "../../shared/menus.js";
import { folderTally, foldersBySection, inSidebarOrder, nameMissing, trashedCopiesIn } from "./review-choices.js";
import { folderPicker } from "./folder-picker.js";
import { clickSelection, displayName, DONT_MAKE, UNSORTED } from "./selection.js";

const WAITING_ON_USER = { offer: "Download models", ask: "Waiting for you" };

export function sidebar(ctx) {
  const { state, view } = ctx;
  const node = el("nav", { className: "folder-sidebar", ariaLabel: "Plan" });
  const listed = () => [...inSidebarOrder(state.choices), ...state.existingFolders()];
  const isFolder = (section) => listed().includes(section);
  const newFolder = el(
    "button",
    { type: "button", className: "folder-sidebar-item folder-sidebar-new" },
    icon("plus"),
    el("span", { className: "folder-sidebar-name" }, "New folder"),
  );
  const startNew = (choice) => {
    view.renaming = { choice, node: renameField(choice) };
    ctx.show(choice);
    selectName();
  };
  newFolder.addEventListener("click", () => startNew(state.addFolder()));

  const forgetFolder = (gone, next) => {
    if (view.renaming?.choice === gone) view.renaming = null;
    if (view.current === gone) ctx.show(next);
    else ctx.redraw.pane();
  };
  /** An Existing Folder stays listed as itself, so it is shown rather than what holds its arrivals. */
  const merge = (sources, into) => {
    const target = state.merge(sources, into);
    if (view.renaming && !state.choices.includes(view.renaming.choice)) view.renaming = null;
    ctx.show(into.kind === "existing" ? into : target);
  };
  const mergeIntoNew = (sources) => {
    const choice = state.addFolder();
    state.merge(sources, choice);
    startNew(choice);
  };
  /** A sheet, as with many folders a menu runs off the screen. The selected ones are listed first. */
  const mergeSheet = (sources) => {
    const others = listed().filter((folder) => !sources.includes(folder));
    folderPicker({
      title: sources.length > 1 ? `Merge ${plural(sources.length, "folder")} into…` : `Merge “${displayName(sources[0])}” into…`,
      folders: sources.length > 1 ? [...sources, ...others] : others,
      label: displayName,
      pick: (into) => merge(sources, into),
      extra: [{ label: "New folder", action: () => mergeIntoNew(sources) }],
    });
  };
  /** As in Finder: the whole selection when `folder` is in it, else `folder` alone. */
  const actedOn = (folder) => (view.picked.has(folder) ? listed().filter((other) => view.picked.has(other)) : [folder]);
  const pick = (choice, { toggle, range }) => {
    const picked = clickSelection(view.picked, listed(), view.pickAnchor, choice, { toggle, range });
    if (picked.size === 0) return;
    if (!range) view.pickAnchor = choice;
    const [only] = picked;
    if (picked.size > 1) ctx.show("picked", picked);
    // Clicking the listed one again leaves the sidebar as it is, so a double-click lands on the same item.
    else if (only !== view.current) ctx.show(only);
  };
  /** Dropped folders may be the ones listed, so something else must be. */
  const leaveUnsorted = (chosen) => {
    for (const choice of chosen) state.leaveUnsorted(choice);
    const gone = chosen.filter((choice) => !state.choices.includes(choice));
    const picked = new Set([...view.picked].filter((choice) => !gone.includes(choice)));
    if (view.current === "picked") ctx.show(picked.size > 1 ? "picked" : "left", picked.size > 1 ? picked : new Set());
    else if (gone.includes(view.current)) forgetFolder(view.current, "left");
    else {
      view.picked = picked;
      ctx.redraw.pane();
    }
  };

  /** Redrawing drops the focus, so it is put back. */
  function draw() {
    const focused = [...node.children].indexOf(document.activeElement);
    const typing = view.renaming?.node.contains(document.activeElement);
    view.redrawing = true;
    node.replaceChildren(
      sidebarItem("duplicates", "Duplicates", trashedCopiesIn(state.duplicates), "", "copies"),
      el("h2", { className: "folder-sidebar-section" }, "Suggested Folders"),
      ...(state.phase === "ready"
        ? [
            ...foldersBySection(state.choices).flatMap(([label, listed]) => [el("h3", { className: "folder-sidebar-group" }, label), ...listed.map(choiceItem)]),
            // The rest of the files are still read, beside the Rules' folders.
            ...(state.more ? [sidebarItem("folders", { reading: "Reading…", stopped: "Reading stopped" }[state.more] ?? "Reading failed", null)] : []),
            newFolder,
            sidebarItem("left", UNSORTED, state.left.size - state.left.trashed.size, "", "files"),
            ...(state.emptyFolders().length > 0 ? [sidebarItem("emptied", "Empty Folders", state.emptyFolders().filter((folder) => state.emptiedTicked.has(folder)).length)] : []),
          ]
        : [foldersItem()]),
      ...existingSection(),
    );
    view.redrawing = false;
    node.children[focused]?.focus();
    if (typing) view.renaming.node.querySelector("input").focus();
  }

  /** Not while reading, as a folder the reading then adds files to would vanish with its marks. */
  function existingSection() {
    const folders = state.phase === "ready" ? state.existingFolders() : [];
    if (folders.length === 0) return [];
    return [el("h2", { className: "folder-sidebar-section" }, "Existing Folders"), ...folders.map(existingItem)];
  }

  function existingItem(folder) {
    const files = state.existingFiles(folder);
    const kept = files.filter((path) => !state.existingMarked(path)).length;
    return sidebarItem(folder, folder.name, kept, files.length > 0 && kept === 0 ? "trashed" : "");
  }

  const filesOf = (folder) => (folder.kind === "existing" ? state.existingFiles(folder) : [...folder.files.keys()]);
  const allMarked = (folder) => (folder.kind === "existing" ? filesOf(folder).every((path) => state.existingMarked(path)) : folderTally(folder).trashed);

  /** On several folders, Keep All only once every one of them is all marked. */
  function markItem(folders) {
    const marked = folders.every((folder) => filesOf(folder).length > 0 && allMarked(folder));
    return {
      label: marked ? "Keep All" : "Mark All as Trash",
      enabled: folders.some((folder) => filesOf(folder).length > 0) && !view.running,
      action: () => {
        state.markFolders(folders, !marked);
        ctx.redraw.pane();
      },
    };
  }

  const mergeItem = (folders) => ({
    label: folders.length > 1 ? `Merge ${plural(folders.length, "Folder")}…` : "Merge into…",
    enabled: listed().length > 1 && !view.running,
    action: () => mergeSheet(folders),
  });

  function existingMenuItems(folder) {
    return [mergeItem([folder]), markItem([folder])];
  }

  function pickedPanel() {
    const folders = listed().filter((folder) => view.picked.has(folder));
    const button = ({ label, enabled, action }) => {
      const node = el("button", { type: "button", className: "small", disabled: !enabled }, label);
      node.addEventListener("click", action);
      return node;
    };
    return [
      el("div", { className: "review-toolbar", role: "toolbar", ariaLabel: "Selected folders" }, button(mergeItem(folders)), button(markItem(folders))),
      el("p", { className: "note" }, `${plural(folders.length, "folder")} selected`),
    ];
  }

  function foldersItem() {
    const needed = WAITING_ON_USER[state.phase];
    if (!needed) return sidebarItem("folders", { reading: "Reading…", stopped: "Reading stopped" }[state.phase] ?? "Suggested Folders", null);
    const item = sidebarItem("folders", needed, null);
    item.querySelector(".folder-sidebar-progress").replaceWith(el("span", { className: "folder-sidebar-dot", ariaHidden: "true" }));
    return item;
  }

  function showProgress(text) {
    view.readingProgress = text;
    const progress = node.querySelector(".folder-sidebar-progress");
    if (progress) progress.textContent = text;
  }

  function choiceItem(choice) {
    if (choice === view.renaming?.choice) return view.renaming.node;
    const { going, trashed } = folderTally(choice);
    const classes = [nameMissing(choice) ? "unnamed" : "", trashed ? "trashed" : ""];
    return sidebarItem(choice, displayName(choice), going, classes.filter(Boolean).join(" "));
  }

  function sidebarItem(section, label, n, className = "", iconName = "folder") {
    const item = el(
      "button",
      { type: "button", className: `folder-sidebar-item ${className}`, ariaCurrent: String(section === view.current || view.picked.has(section)), title: label },
      icon(iconName),
      el("span", { className: "folder-sidebar-name" }, label),
      section === "folders"
        ? el("span", { className: "muted folder-sidebar-count folder-sidebar-progress" }, view.readingProgress)
        : el("span", { className: "muted folder-sidebar-count" }, n == null ? "" : count(n)),
    );
    if (state.choices.includes(section)) item.dataset.section = String(state.choices.indexOf(section));
    item.addEventListener("click", (event) => {
      if (isFolder(section)) pick(section, { toggle: event.metaKey || event.ctrlKey, range: event.shiftKey });
      // A redraw here would break a double-click.
      else if (section !== view.current) ctx.show(section);
    });
    if (state.choices.includes(section)) {
      item.addEventListener("dblclick", () => rename(section, item));
      item.addEventListener("keydown", (event) => {
        if (event.key !== "Enter" || section !== view.current) return;
        event.preventDefault();
        rename(section, item);
      });
    }
    if (isFolder(section)) item.addEventListener("contextmenu", (event) => folderMenu(section, event));
    if (isFolder(section) || section === "left") dropTarget(item, section);
    return item;
  }

  /** Dropping does what Move to does. */
  function dropTarget(item, section) {
    const accepts = () => view.dragging && section !== view.current;
    item.addEventListener("dragover", (event) => {
      if (!accepts()) return;
      event.preventDefault();
      event.dataTransfer.dropEffect = "move";
      item.classList.add("drop-target");
    });
    item.addEventListener("dragleave", () => item.classList.remove("drop-target"));
    item.addEventListener("drop", (event) => {
      item.classList.remove("drop-target");
      if (!accepts()) return;
      event.preventDefault();
      ctx.selection.drop(section);
    });
  }

  /** For the menu bar, which lists them. Several selected can merge into one of themselves. */
  const mergeTargets = (sources) =>
    listed()
      .filter((other) => sources.length > 1 || !sources.includes(other))
      .map((into) => ({ label: displayName(into), action: () => merge(sources, into) }));

  /** "Don't make this folder" is the pane's toolbar button, so the ⋯ menu leaves it out. */
  function folderMenuItems(choice) {
    return [{ label: "Rename", shortcut: "rename", action: () => renameListed(choice) }, mergeItem([choice]), markItem([choice])];
  }

  /** "Don't make" only when every one is a Suggested Folder: an Existing Folder is there already. */
  function folderMenu(folder, event) {
    event.preventDefault();
    const chosen = actedOn(folder);
    if (chosen.length === 1 && folder.kind === "existing") return showMenu(existingMenuItems(folder));
    if (chosen.length === 1) return showMenu([...folderMenuItems(folder), { separator: true }, { label: DONT_MAKE, action: () => leaveUnsorted([folder]) }]);
    const suggested = chosen.every((other) => other.kind !== "existing");
    showMenu([
      mergeItem(chosen),
      markItem(chosen),
      ...(suggested ? [{ separator: true }, { label: `Don't make ${plural(chosen.length, "folder")}`, action: () => leaveUnsorted(chosen) }] : []),
    ]);
  }

  function renameListed(choice) {
    if (view.current !== choice) ctx.show(choice);
    const item = [...node.children].find((child) => child.dataset.section === String(state.choices.indexOf(choice)));
    if (item) rename(choice, item);
  }

  /**
   * Rename only while focus is on the item or nowhere, so Return keeps its meaning everywhere
   * else.
   */
  function menuItems() {
    if (view.renaming) return {};
    if (view.current === "picked") return { mergeInto: mergeTargets(listed().filter((folder) => view.picked.has(folder))) };
    if (view.current?.kind === "existing") return { mergeInto: mergeTargets([view.current]) };
    const choice = state.choices.includes(view.current) ? view.current : null;
    if (!choice) return {};
    const focused = document.activeElement;
    const onItem = focused === document.body || focused?.dataset?.section === String(state.choices.indexOf(choice));
    return { rename: onItem ? () => renameListed(choice) : null, mergeInto: mergeTargets([choice]) };
  }

  function rename(choice, item) {
    view.renaming = { choice, node: renameField(choice) };
    item.replaceWith(view.renaming.node);
    selectName();
  }

  function selectName() {
    const input = view.renaming.node.querySelector("input");
    input.focus();
    input.select();
  }

  /** An empty name is refused, as a folder can't be made without one. */
  function renameField(choice) {
    const before = choice.name;
    const input = el("input", { type: "text", className: "folder-sidebar-rename", value: choice.name, ariaLabel: "Folder name", spellcheck: false });
    const error = el("p", { className: "status error folder-name-error" });
    const field = el("div", { className: "folder-sidebar-renaming" }, el("div", { className: "folder-sidebar-item" }, icon("folder"), input), error);
    const named = () => {
      ctx.folders.drawName(choice);
      ctx.redraw.header();
    };
    const end = (save) => {
      // Already ended: replacing the field can blur it.
      if (view.renaming?.choice !== choice) return;
      if (!save) state.rename(choice, before);
      view.renaming = null;
      const hadFocus = field.contains(document.activeElement);
      const item = choiceItem(choice);
      field.replaceWith(item);
      if (hadFocus) item.focus();
      named();
    };
    input.addEventListener("input", () => {
      state.rename(choice, input.value);
      showStatus(error, "");
      input.ariaInvalid = "false";
      named();
    });
    input.addEventListener("keydown", (event) => {
      if (event.key === "Escape") {
        event.preventDefault();
        end(false);
      } else if (event.key === "Enter") {
        event.preventDefault();
        if (input.value.trim()) return end(true);
        showStatus(error, "A folder needs a name.", true);
        input.ariaInvalid = "true";
      }
    });
    input.addEventListener("blur", () => view.redrawing || end(input.value.trim() !== ""));
    return field;
  }

  return { node, draw, showProgress, menuItems, folderMenuItems, existingMenuItems, pickedPanel, leaveUnsorted };
}
