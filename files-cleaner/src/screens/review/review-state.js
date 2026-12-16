// No DOM and no Tauri, so it can be tested. The screen changes it only through its methods.
import { formatSize, plural } from "../../shared/format.js";
import {
  addFolder,
  copiesText,
  filedCopy,
  filedCopyTrashed,
  folderApproval,
  initialChoices,
  initialDuplicates,
  leaveUnsorted,
  LeftFiles,
  markedTrash,
  mergeFolder,
  moveFile,
  moveToOtherFolder,
  placeDuplicates,
  planChoices,
  planDuplicates,
  setCopy,
  trashedCopies,
  trashedCopiesIn,
} from "./review-choices.js";

/** Each pane's button approves its own part of the Plan. */
export const PANES = ["duplicates", "folders", "left", "emptied"];

export class ReviewState {
  /** "ask" means reading would take long, so it waits for the user; "stopped" that they stopped it. */
  phase = "reading";
  /** Null unless the Rules' folders are shown while the rest is still read, or failed or was stopped. */
  more = null;
  grouping = null;
  choices = [];
  left = new LeftFiles();
  /** The Empty Folders the scan found; one a Session empties goes in that Session instead. */
  emptied = [];
  emptiedTicked = new Set();
  /** Existing Folders' files marked Trash, but for duplicate copies, whose mark is their fate. */
  existingTrashed = new Set();
  /** Each holds the files of its own still there; a file moved out goes back there when left unsorted. */
  #existing;
  #home = new Map();
  #root;
  #separator;
  #sizes;
  #modified;
  #readAs;

  constructor(result, duplicateGroups, separator = "/") {
    this.#root = result.root;
    this.#separator = separator;
    this.#sizes = new Map(result.entries.map((entry) => [entry.path, entry.size]));
    this.#modified = new Map(result.entries.map((entry) => [entry.path, entry.modified]));
    const existing = new Map((result.folders ?? []).map((path) => [path, { kind: "existing", path, name: path.slice(path.lastIndexOf(separator) + 1), files: new Set() }]));
    for (const { path } of result.entries) {
      const end = path.indexOf(separator, result.root.length + separator.length);
      const home = end === -1 ? null : existing.get(path.slice(0, end));
      home?.files.add(path);
      if (home) this.#home.set(path, home);
    }
    this.#existing = [...existing.values()].sort((a, b) => a.name.localeCompare(b.name));
    for (const folder of this.#existing) folder.hadFiles = folder.files.size > 0;
    this.emptied = [...(result.emptyFolders ?? [])];
    this.emptiedTicked = new Set(this.emptied);
    this.duplicates = initialDuplicates(duplicateGroups);
    this.duplicateOf = new Map(this.duplicates.flatMap((duplicate) => duplicate.group.copies.map((copy) => [copy.path, duplicate])));
    // Only the first copy is read, so any other is looked up through it.
    this.#readAs = new Map(duplicateGroups.flatMap((group) => group.copies.map((copy) => [copy.path, group.copies[0].path])));
  }

  summaryOf(path) {
    return this.grouping?.summaries[this.#readAs.get(path) ?? path];
  }

  kindOf(path) {
    return this.grouping?.kinds[this.#readAs.get(path) ?? path];
  }

  sizeOf(path) {
    return this.#sizes.get(path);
  }

  modifiedOf(path) {
    return this.#modified.get(path);
  }

  waitFor(phase) {
    if (this.phase === "ready") this.more = phase;
    else this.phase = phase;
  }

  showRuled(grouping) {
    this.ready(grouping);
    this.more = "reading";
  }

  /** Once the Rules' folders are shown it only adds to them, as the user may have changed them. */
  ready(grouping) {
    if (this.phase === "ready") return this.#addRest(grouping);
    this.grouping = grouping;
    this.choices = initialChoices(grouping.folders);
    for (const path of grouping.ungrouped) this.left.add(path);
    placeDuplicates(this.choices, this.left, this.duplicates);
    this.phase = "ready";
    return this.choices;
  }

  /**
   * The user may have changed the Rules' folders meanwhile, so only files still left unsorted and
   * not trashed are added.
   */
  #addRest(grouping) {
    this.grouping = grouping;
    this.more = null;
    // The tool lists a group by its first copy, but its Filed Copy may be another by now.
    const take = (path, choice) => {
      const duplicate = this.duplicateOf.get(path);
      if (duplicate && !duplicate.placed) {
        if (duplicate.emptyPlace?.choice !== null) return false;
        duplicate.emptyPlace = { choice, file: "inFolder" };
        return true;
      }
      const placed = duplicate ? duplicate.placed : path;
      if (!this.left.has(placed) || this.left.trashed.has(placed)) return false;
      this.left.delete(placed);
      choice.files.set(placed, "inFolder");
      return true;
    };
    const added = [];
    for (const folder of grouping.folders) {
      if (folder.basis === "rule") {
        const name = folder.name.toLowerCase();
        const choice = this.choices.find((c) => c.folder.rule && c.folder.name.toLowerCase() === name);
        for (const path of choice ? folder.files : []) take(path, choice);
        continue;
      }
      const [choice] = initialChoices([folder]);
      choice.files.clear();
      if (folder.files.map((path) => take(path, choice)).includes(true)) added.push(choice);
    }
    this.choices.push(...added);
    return added;
  }

  /** The scan doesn't know where a moved copy went, so it can't be planned for Trash. */
  movedCopies = new Set();

  setCopy(duplicate, path, fate) {
    if (this.movedCopies.has(path)) return;
    setCopy(duplicate, path, fate, this.choices, this.left);
  }

  /** A group left with one copy is dropped: that copy is now a file like any other. */
  copiesTrashed(paths) {
    const gone = new Set(paths);
    for (const duplicate of this.duplicates) {
      for (const path of gone) duplicate.copies.delete(path);
      duplicate.group = { ...duplicate.group, copies: duplicate.group.copies.filter((copy) => !gone.has(copy.path)) };
    }
    this.duplicates = this.duplicates.filter((duplicate) => duplicate.copies.size > 1);
  }

  /**
   * A folder a Suggested Folder adds files to is listed as that Suggested Folder instead. One whose
   * files all leave in the Plan is gone from the list, as it will be trashed once they have.
   */
  existingFolders() {
    const addedTo = new Set(this.choices.filter((choice) => choice.choice === "addTo" && choice.section !== "existing").map((choice) => choice.folder.existing));
    return this.#existing.filter((folder) => !addedTo.has(folder.path) && (!folder.hadFiles || folder.files.size > 0 || this.#arriving(folder)?.files.size > 0));
  }

  /** The files it holds now and those the Plan moves into it. */
  existingFiles(folder) {
    return [...folder.files, ...(this.#arriving(folder)?.files.keys() ?? [])];
  }

  /** Holds the files moved into an Existing Folder, which stays listed as one. */
  #arriving(folder) {
    return this.choices.find((choice) => choice.section === "existing" && choice.folder.existing === folder.path) ?? null;
  }

  #receiving(folder) {
    const found = this.choices.find((choice) => choice.choice === "addTo" && choice.folder.existing === folder.path);
    if (found) return found;
    const choice = addFolder(this.choices, folder.name, folder.path);
    choice.section = "existing";
    return choice;
  }

  existingMarked(path) {
    const arriving = this.choices.find((choice) => choice.section === "existing" && choice.files.has(path));
    if (arriving) return arriving.files.get(path) === "trash";
    const duplicate = this.duplicateOf.get(path);
    return duplicate ? duplicate.copies.get(path) === "trash" : this.existingTrashed.has(path);
  }

  /** A mark Trash belongs to the file, so a duplicate copy's is its fate in the Duplicates too. */
  markExisting(paths, trashed) {
    for (const path of paths) {
      const arriving = this.choices.find((choice) => choice.section === "existing" && choice.files.has(path));
      const duplicate = this.duplicateOf.get(path);
      if (arriving) arriving.files.set(path, trashed ? "trash" : "inFolder");
      else if (duplicate) this.setCopy(duplicate, path, trashed ? "trash" : "keep");
      else if (trashed) this.existingTrashed.add(path);
      else this.existingTrashed.delete(path);
    }
  }

  /** Where it sits now is its home, so it is marked there. */
  #marked(path) {
    return this.#home.get(path)?.files.has(path) ? this.existingMarked(path) : markedTrash(this.choices, this.left, path);
  }

  markAll(choice, trashed) {
    for (const path of choice.files.keys()) choice.files.set(path, trashed ? "trash" : "inFolder");
  }

  /**
   * Only in the Existing Folders listed, as one a Suggested Folder adds to isn't trashed from here.
   * A duplicate copy is left to the Duplicates part, or it would be counted on both buttons.
   */
  #existingMarkedPaths() {
    return this.existingFolders().flatMap((folder) => [...folder.files].filter((path) => this.existingTrashed.has(path)));
  }

  /** Not one the Plan moves files into, or it would be gone before they arrive. */
  emptyFolders() {
    const into = this.choices
      .filter((choice) => choice.files.size > 0)
      .map((choice) => (choice.choice === "addTo" ? choice.folder.existing : choice.choice === "createIn" ? choice.elsewhere : null))
      .filter(Boolean);
    return this.emptied.filter((folder) => !into.some((path) => path === folder || path.startsWith(folder + this.#separator)));
  }

  /** What the pane's button would run, as one Session, and the button's label. */
  approval(pane) {
    const none = { duplicates: [], folders: [], emptied: [], blocked: false };
    if (pane === "duplicates") {
      const n = trashedCopiesIn(this.duplicates);
      const size = this.duplicates.reduce((sum, duplicate) => sum + duplicate.group.size * trashedCopies(duplicate), 0);
      const label = n > 0 ? `Trash ${copiesText(n)} (${formatSize(size)})` : "No copies to trash";
      return { ...none, duplicates: planDuplicates(this.duplicates), label, count: n };
    }
    if (pane === "folders") return { ...none, ...folderApproval(this.choices, this.#separator) };
    if (pane === "left") {
      const existing = this.#existingMarkedPaths();
      const n = new Set([...this.left.trashed, ...existing]).size;
      return { ...none, folders: planChoices([], this.left, existing), label: n > 0 ? `Trash ${plural(n, "file")}` : "No files marked Trash", count: n };
    }
    const ticked = this.emptyFolders().filter((folder) => this.emptiedTicked.has(folder));
    const label = ticked.length > 0 ? `Trash ${plural(ticked.length, "empty folder")}` : "No folders ticked";
    return { ...none, emptied: ticked, label, count: ticked.length };
  }

  /** Reading may still add folders, so the Plan isn't done until it has. */
  nothingLeft() {
    return this.phase === "ready" && !this.more && PANES.every((pane) => this.approval(pane).count === 0);
  }

  /**
   * These Operations ran and stayed so. A Filed Copy that moved is shown where it went, as its
   * Duplicate Group may still be approved after.
   */
  settled(outcomes) {
    const moved = outcomes.filter((outcome) => outcome.kind === "move" && outcome.destination);
    for (const { source, destination } of moved) this.#relocate(source, destination);
    this.gone(outcomes.filter((outcome) => outcome.kind !== "createFolder").map((outcome) => outcome.source));
  }

  #relocate(from, to) {
    const duplicate = this.duplicateOf.get(from);
    if (!duplicate) return;
    const inRoot = to.startsWith(this.#root + this.#separator);
    const relativePath = (inRoot ? to.slice(this.#root.length + this.#separator.length) : to).split(this.#separator).filter(Boolean);
    duplicate.copies = new Map([...duplicate.copies].map(([path, fate]) => [path === from ? to : path, fate]));
    duplicate.group = { ...duplicate.group, copies: duplicate.group.copies.map((copy) => (copy.path === from ? { ...copy, path: to, relativePath } : copy)) };
    if (duplicate.placed === from) duplicate.placed = to;
    this.movedCopies.add(to);
    this.duplicateOf.set(to, duplicate);
    this.#readAs.set(to, this.#readAs.get(from) ?? from);
    this.#sizes.set(to, this.#sizes.get(from));
    this.#modified.set(to, this.#modified.get(from));
  }

  /** A Session moved or trashed these and they stayed so: they're no longer where the Review has them. */
  gone(paths) {
    const gone = new Set(paths);
    for (const path of gone) {
      this.left.delete(path);
      this.existingTrashed.delete(path);
      for (const folder of this.#existing) folder.files.delete(path);
    }
    this.#existing = this.#existing.filter((folder) => !gone.has(folder.path) && (!folder.hadFiles || folder.files.size > 0));
    const inside = (folder) => [...gone].some((path) => folder === path || folder.startsWith(path + this.#separator));
    this.emptied = this.emptied.filter((folder) => !inside(folder));
    for (const choice of [...this.choices]) {
      const had = [...gone].filter((path) => choice.files.delete(path)).length > 0;
      if (had && choice.files.size === 0) this.leaveUnsorted(choice);
    }
    // The other copies first, so the one kept in a Filed Copy's place is one still there.
    const filedGone = this.duplicates.filter((duplicate) => gone.has(filedCopy(duplicate)));
    const filed = new Set(filedGone.map(filedCopy));
    this.copiesTrashed([...gone].filter((path) => !filed.has(path)));
    for (const duplicate of filedGone) {
      if (this.duplicates.includes(duplicate)) filedCopyTrashed(duplicate, this.choices, this.left);
    }
    this.duplicates = this.duplicates.filter((duplicate) => duplicate.copies.size > 1);
  }

  setFile(choice, path, file) {
    choice.files.set(path, file);
  }

  trashLeft(path, trashed) {
    if (trashed) this.left.trashed.add(path);
    else this.left.trashed.delete(path);
  }

  rename(choice, name) {
    choice.name = name;
  }

  setChoice(choice, value, elsewhere = choice.elsewhere) {
    choice.choice = value;
    choice.elsewhere = elsewhere;
  }

  addFolder() {
    return addFolder(this.choices);
  }

  /** `to` is a Suggested Folder, an Existing Folder, or null for where the file was. */
  move(paths, to) {
    for (const path of paths) this.#moveOne(path, to);
  }

  #moveOne(path, to) {
    if (this.#marked(path)) return;
    const home = this.#home.get(path);
    const target = to?.kind === "existing" ? (to === home ? null : this.#receiving(to)) : to;
    if (!home) return moveFile(this.choices, this.left, path, target);
    for (const choice of this.choices) {
      choice.files.delete(path);
      choice.under.delete(path);
    }
    home.files.delete(path);
    if (target) target.files.set(path, "inFolder");
    else home.files.add(path);
  }

  /** `onto` is a sidebar item: a Suggested Folder, an Existing Folder or "left". */
  drop(paths, onto) {
    this.move(paths, onto === "left" ? null : onto);
  }

  moveToOther(paths, folder, separator) {
    const existing = this.#existing.find((candidate) => candidate.path === folder);
    if (existing) {
      this.move(paths, existing);
      return this.#receiving(existing);
    }
    return moveToOtherFolder(
      this.choices,
      this.left,
      paths,
      folder,
      separator,
      (path, to) => this.#moveOne(path, to),
      (path) => this.#marked(path),
    );
  }

  /** Into a Suggested Folder or an Existing Folder; the one it ends up in is returned. */
  merge(sources, into) {
    const target = into.kind === "existing" ? this.#receiving(into) : into;
    for (const from of sources) {
      if (from === into || from === target) continue;
      if (from.kind === "existing") this.#mergeExisting(from, target);
      else mergeFolder(this.choices, this.duplicates, from, target);
    }
    return target;
  }

  /**
   * Everything in it moves, keeping its subfolders, with its marks. A duplicate copy marked Trash
   * stays, as the Duplicates trash it where it is.
   */
  #mergeExisting(folder, target) {
    const arriving = this.#arriving(folder);
    if (arriving && arriving !== target) mergeFolder(this.choices, this.duplicates, arriving, target);
    for (const path of [...folder.files]) {
      if (this.duplicateOf.get(path)?.copies.get(path) === "trash") continue;
      folder.files.delete(path);
      this.left.delete(path);
      target.files.set(path, this.existingTrashed.has(path) ? "trash" : "inFolder");
      this.existingTrashed.delete(path);
      const parts = path.slice(folder.path.length + this.#separator.length).split(this.#separator).slice(0, -1);
      if (parts.length > 0) target.under.set(path, parts);
    }
  }

  /** An Existing Folder's files go back into it, with their marks. */
  leaveUnsorted(choice) {
    for (const [path, file] of choice.files) {
      const home = this.#home.get(path);
      if (!home) continue;
      choice.files.delete(path);
      home.files.add(path);
      if (file === "trash") this.existingTrashed.add(path);
    }
    leaveUnsorted(this.choices, this.left, this.duplicates, choice);
  }

  markFolders(folders, trashed) {
    for (const folder of folders) {
      if (folder.kind === "existing") this.markExisting(this.existingFiles(folder), trashed);
      else this.markAll(folder, trashed);
    }
  }

  movable(paths) {
    return paths.filter((path) => !this.#marked(path)).length;
  }

  tickEmptied(folder, ticked) {
    if (ticked) this.emptiedTicked.add(folder);
    else this.emptiedTicked.delete(folder);
  }
}
