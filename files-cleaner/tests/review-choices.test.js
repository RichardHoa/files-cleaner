import assert from "node:assert/strict";
import { test } from "node:test";
import {
  byKindNewestFirst,
  kindSections,
  folderApproval,
  folderTally,
  initialChoices,
  initialDuplicates,
  leaveUnsorted,
  LeftFiles,
  matchingFolders,
  mergeFolder,
  moveFile,
  moveToOtherFolder,
  planChoices,
  planDuplicates,
  setCopy,
} from "../src/screens/review/review-choices.js";

test("a file dragged to another folder leaves the first, and an emptied folder isn't planned", () => {
  const choices = initialChoices([
    { name: "IELTS", files: ["/d/a.pdf"], existing: null },
    { name: "Labs", files: ["/d/b.pdf"], existing: null },
  ]);
  const left = new Set(["/d/c.pdf"]);
  moveFile(choices, left, "/d/a.pdf", choices[1]);
  moveFile(choices, left, "/d/c.pdf", choices[1]);
  assert.deepEqual(planChoices(choices), [
    {
      name: "Labs",
      choice: { type: "createHere" },
      files: [
        ["/d/b.pdf", "inFolder"],
        ["/d/a.pdf", "inFolder"],
        ["/d/c.pdf", "inFolder"],
      ],
    },
  ]);
  assert.equal(left.size, 0);
});

test("merging moves every file into the target, which keeps its name, and drops the merged folder", () => {
  const choices = initialChoices([
    { name: "IELTS", files: ["/d/a.pdf", "/d/b.pdf"], existing: null },
    { name: "Labs", files: ["/d/c.pdf"], existing: null },
  ]);
  const [ielts, labs] = choices;
  ielts.files.set("/d/b.pdf", "trash");
  mergeFolder(choices, [], ielts, labs);
  assert.deepEqual(planChoices(choices), [
    {
      name: "Labs",
      choice: { type: "createHere" },
      files: [
        ["/d/c.pdf", "inFolder"],
        ["/d/a.pdf", "inFolder"],
        ["/d/b.pdf", "trash"],
      ],
    },
  ]);
});

test("leaving a folder's files unsorted drops the emptied folder, and a group with no copy kept comes back there too", () => {
  const { duplicate, choices, left } = threeCopies();
  setCopy(duplicate, "/d/a.pdf", "trash", choices, left);
  leaveUnsorted(choices, left, [duplicate], choices[0]);
  assert.deepEqual(choices, []);
  assert.deepEqual([...left], ["/d/b.pdf"]);

  setCopy(duplicate, "/d/x/a.pdf", "keep", choices, left);
  assert.deepEqual([...left], ["/d/b.pdf", "/d/x/a.pdf"]);
});

test("files moved to another folder end up there in the Plan, and one already in it stays where it is", () => {
  const choices = initialChoices([{ name: "Labs", files: ["/d/a.pdf"], existing: null }]);
  const left = new LeftFiles(["/d/b.pdf", "/other/c.pdf"]);

  moveToOtherFolder(choices, left, ["/d/a.pdf", "/other/c.pdf"], "/other", "/");
  moveToOtherFolder(choices, left, ["/d/b.pdf"], "/other", "/");

  assert.deepEqual(planChoices(choices, left), [
    {
      name: "other",
      choice: { type: "addTo", folder: "/other" },
      files: [
        ["/d/a.pdf", "inFolder"],
        ["/d/b.pdf", "inFolder"],
      ],
    },
  ]);
  assert.deepEqual([...left], ["/other/c.pdf"]);
});

test("a file left where it is can be trashed, and stays there with its mark when moved", () => {
  const choices = initialChoices([{ name: "Labs", files: [], existing: null }]);
  const left = new LeftFiles(["/d/a.pdf", "/d/b.pdf"]);
  left.trashed.add("/d/a.pdf");
  left.trashed.add("/d/b.pdf");

  moveFile(choices, left, "/d/b.pdf", choices[0]);

  assert.deepEqual(planChoices(choices, left), [
    {
      name: "Left where they are",
      choice: { type: "trashAll" },
      files: [
        ["/d/a.pdf", "inFolder"],
        ["/d/b.pdf", "inFolder"],
      ],
    },
  ]);
});

test("the folders' count leaves out a file already in the folder it goes to, and names the folders files move into", () => {
  const choices = initialChoices([{ name: "Old", files: ["/d/Old/a.pdf", "/d/b.pdf"], existing: "/d/Old" }]);
  const { label, count } = folderApproval(choices, "/");
  assert.deepEqual({ label, count }, { label: "Move 1 file into 1 folder", count: 1 });
});

test("files left where they are go by kind, Other last, each kind newest first", () => {
  const kinds = { "a.pdf": "Documents", "b.html": "Code", "c.pdf": "Documents", "d.xyz": "Other" };
  const dates = { "a.pdf": 1, "b.html": 5, "c.pdf": 3, "d.xyz": 9 };
  const sorted = byKindNewestFirst(Object.keys(kinds), (p) => kinds[p], (p) => dates[p]);
  assert.deepEqual(sorted, [
    ["Code", ["b.html"]],
    ["Documents", ["c.pdf", "a.pdf"]],
    ["Other", ["d.xyz"]],
  ]);
});

test("a folder's files show by kind with the full count, only as many as the limit, and no heading for one kind", () => {
  const kinds = { "a.pdf": "Documents", "b.png": "Images", "c.pdf": "Documents", "d.png": "Images" };
  const dates = { "a.pdf": 1, "b.png": 5, "c.pdf": 3, "d.png": 9 };
  const sections = kindSections(Object.keys(kinds), (p) => kinds[p], (p) => dates[p], 3);
  assert.deepEqual(sections, [
    { kind: "Documents", total: 2, files: ["c.pdf", "a.pdf"] },
    { kind: "Images", total: 2, files: ["d.png"] },
  ]);
  assert.deepEqual(kindSections(["a.pdf", "c.pdf"], (p) => kinds[p], (p) => dates[p], 50), [{ kind: null, total: 2, files: ["c.pdf", "a.pdf"] }]);
});

function threeCopies() {
  const [duplicate] = initialDuplicates([{ size: 3, copies: [{ path: "/d/a.pdf" }, { path: "/d/x/a.pdf" }, { path: "/d/y/a.pdf" }] }]);
  const choices = initialChoices([{ name: "Labs", files: ["/d/b.pdf", "/d/a.pdf"], existing: null }]);
  return { duplicate, choices, left: new LeftFiles() };
}

test("keeping two copies files the first and lists the second under Left; trashing the Filed Copy hands its place to the next", () => {
  const { duplicate, choices, left } = threeCopies();
  setCopy(duplicate, "/d/x/a.pdf", "keep", choices, left);
  assert.deepEqual(planDuplicates([duplicate]), [{ kept: "/d/a.pdf", trash: ["/d/y/a.pdf"] }]);
  assert.deepEqual(planChoices(choices)[0].files, [
    ["/d/b.pdf", "inFolder"],
    ["/d/a.pdf", "inFolder"],
  ]);
  assert.deepEqual([...left], ["/d/x/a.pdf"]);

  setCopy(duplicate, "/d/a.pdf", "trash", choices, left);
  assert.deepEqual(planDuplicates([duplicate]), [{ kept: "/d/x/a.pdf", trash: ["/d/a.pdf", "/d/y/a.pdf"] }]);
  assert.deepEqual(planChoices(choices)[0].files, [
    ["/d/b.pdf", "inFolder"],
    ["/d/x/a.pdf", "inFolder"],
  ]);
  assert.equal(left.size, 0);
});

test("a copy kept is never trashed because the copy before it was marked Trash in its folder", () => {
  const { duplicate, choices, left } = threeCopies();
  setCopy(duplicate, "/d/x/a.pdf", "keep", choices, left);
  choices[0].files.set("/d/a.pdf", "trash");
  setCopy(duplicate, "/d/a.pdf", "trash", choices, left);
  assert.equal(choices[0].files.get("/d/x/a.pdf"), "inFolder");
});

test("trashing every copy takes the group out of its folder, and keeping one again puts it back", () => {
  const { duplicate, choices, left } = threeCopies();
  setCopy(duplicate, "/d/a.pdf", "trash", choices, left);
  assert.deepEqual(planDuplicates([duplicate]), [{ kept: null, trash: ["/d/a.pdf", "/d/x/a.pdf", "/d/y/a.pdf"] }]);
  assert.deepEqual(planChoices(choices)[0].files, [["/d/b.pdf", "inFolder"]]);

  setCopy(duplicate, "/d/y/a.pdf", "keep", choices, left);
  assert.deepEqual(planChoices(choices)[0].files, [
    ["/d/b.pdf", "inFolder"],
    ["/d/y/a.pdf", "inFolder"],
  ]);
  assert.equal(left.size, 0);
});

test("a folder counts only the files going into it, and is trashed once every file is", () => {
  const [folder] = initialChoices([{ name: "Labs", files: ["/d/a.pdf", "/d/b.pdf"], existing: null }]);
  folder.files.set("/d/a.pdf", "trash");
  assert.deepEqual(folderTally(folder), { going: 1, trashed: false });
  folder.files.set("/d/b.pdf", "trash");
  assert.deepEqual(folderTally(folder), { going: 0, trashed: true });
});

test("the Move to picker keeps only the folders whose shown name has what was typed, in any case", () => {
  const choices = initialChoices(["IELTS", "Lab reports", ""].map((name) => ({ name, files: [], existing: null, basis: "topic" })));

  assert.deepEqual(
    matchingFolders(choices, "  NO ", (choice) => choice.name || "No name").map((choice) => choice.name),
    [""],
  );
});
