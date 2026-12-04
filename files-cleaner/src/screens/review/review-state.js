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
  /** Offered only once a Move has emptied them. */
  emptied = [];
  emptiedTicked = new Set();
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
      const n = this.left.trashed.size;
      return { ...none, folders: planChoices([], this.left), label: n > 0 ? `Trash ${plural(n, "file")}` : "No files marked Trash", count: n };
    }
    const ticked = this.emptied.filter((op) => this.emptiedTicked.has(op.id)).map((op) => op.source);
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
    const ran = new Set(outcomes.map((outcome) => outcome.operationId));
    this.setEmptied(this.emptied.filter((op) => !ran.has(op.id)));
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
    for (const path of gone) this.left.delete(path);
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

  move(paths, to) {
    for (const path of paths) moveFile(this.choices, this.left, path, to);
  }

  /** `onto` is a sidebar item: a Suggested Folder or "left". */
  drop(paths, onto) {
    this.move(paths, onto === "left" ? null : onto);
  }

  moveToOther(paths, folder, separator) {
    return moveToOtherFolder(this.choices, this.left, paths, folder, separator);
  }

  merge(from, into) {
    mergeFolder(this.choices, this.duplicates, from, into);
  }

  leaveUnsorted(choice) {
    leaveUnsorted(this.choices, this.left, this.duplicates, choice);
  }

  movable(paths) {
    return paths.filter((path) => !markedTrash(this.choices, this.left, path)).length;
  }

  /** Ticks survive, as the same folder keeps its id; new ones start unticked, as the planner has them. */
  setEmptied(operations) {
    this.emptied = operations;
    this.emptiedTicked = new Set(operations.filter((op) => !op.error && (this.emptiedTicked.has(op.id) || op.ticked)).map((op) => op.id));
  }

  tickEmptied(id, ticked) {
    if (ticked) this.emptiedTicked.add(id);
    else this.emptiedTicked.delete(id);
  }
}
