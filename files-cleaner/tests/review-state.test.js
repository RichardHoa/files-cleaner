import assert from "node:assert/strict";
import { test } from "node:test";
import { folderTally, planChoices, planDuplicates } from "../src/screens/review/review-choices.js";
import { ReviewState } from "../src/screens/review/review-state.js";

function twoFolders() {
  const paths = ["/d/a.pdf", "/d/b.pdf", "/d/c.pdf"];
  const state = new ReviewState({ root: "/d", entries: paths.map((path) => ({ path, size: 1, modified: 0 })) }, []);
  state.ready({
    folders: [
      { name: "IELTS", files: ["/d/a.pdf", "/d/b.pdf"], existing: null, basis: "topic" },
      { name: "Labs", files: ["/d/c.pdf"], existing: null, basis: "topic" },
    ],
    ungrouped: [],
    summaries: {},
    kinds: {},
  });
  return state;
}

test("taking a file out of a folder leaves it where it is in the Plan", () => {
  const state = twoFolders();

  state.move(["/d/a.pdf"], null);

  assert.deepEqual([...state.left], ["/d/a.pdf"]);
  assert.deepEqual(planChoices(state.choices, state.left), [
    { name: "IELTS", choice: { type: "createHere" }, files: [["/d/b.pdf", "inFolder"]] },
    { name: "Labs", choice: { type: "createHere" }, files: [["/d/c.pdf", "inFolder"]] },
  ]);
});

test("moving files skips one marked Trash, which keeps its mark where it is", () => {
  const state = twoFolders();
  const [ielts, labs] = state.choices;
  state.setFile(ielts, "/d/a.pdf", "trash");

  state.move(["/d/a.pdf", "/d/b.pdf"], labs);

  assert.deepEqual([...ielts.files], [["/d/a.pdf", "trash"]]);
  assert.deepEqual([...labs.files.keys()], ["/d/c.pdf", "/d/b.pdf"]);
});

test("not making a folder sends all its files to Unsorted, marks Trash kept, and the folder goes away", () => {
  const state = twoFolders();
  const [ielts, labs] = state.choices;
  state.setFile(ielts, "/d/a.pdf", "trash");

  state.leaveUnsorted(ielts);

  assert.deepEqual([...state.left], ["/d/a.pdf", "/d/b.pdf"]);
  assert.deepEqual([...state.left.trashed], ["/d/a.pdf"]);
  assert.deepEqual(state.choices, [labs]);
});

test("dragging files onto a folder or onto Unsorted gives the same state as Move to", () => {
  const dragged = twoFolders();
  const moved = twoFolders();

  dragged.drop(["/d/a.pdf"], dragged.choices[1]);
  dragged.drop(["/d/b.pdf"], "left");
  moved.move(["/d/a.pdf"], moved.choices[1]);
  moved.move(["/d/b.pdf"], null);

  assert.deepEqual(planChoices(dragged.choices, dragged.left), planChoices(moved.choices, moved.left));
  assert.deepEqual([...dragged.left], [...moved.left]);
});

test("trashing every file of a folder grays it out in the sidebar and plans each file as a Trash, with no folder made", () => {
  const state = twoFolders();
  const [ielts] = state.choices;

  for (const path of ielts.files.keys()) state.setFile(ielts, path, "trash");

  assert.deepEqual(folderTally(ielts), { going: 0, trashed: true });
  assert.deepEqual(planChoices(state.choices, state.left)[0], {
    name: "IELTS",
    choice: { type: "trashAll" },
    files: [
      ["/d/a.pdf", "trash"],
      ["/d/b.pdf", "trash"],
    ],
  });

  for (const path of ielts.files.keys()) state.setFile(ielts, path, "inFolder");
  assert.deepEqual(folderTally(ielts), { going: 2, trashed: false });
});

test("the folders read later join the Rules' folders shown first, keeping what the user did meanwhile", () => {
  const paths = ["/d/trip.jpg", "/d/plan.pdf", "/d/a.pdf", "/d/b.pdf"];
  const state = new ReviewState({ root: "/d", entries: paths.map((path) => ({ path, size: 1, modified: 0 })) }, []);
  const rule = { groupBy: { type: "folder", name: "Trip" } };
  const trip = { name: "Trip", files: ["/d/trip.jpg"], existing: null, basis: "rule", rule };
  state.showRuled({ folders: [trip], ungrouped: ["/d/plan.pdf", "/d/a.pdf", "/d/b.pdf"], summaries: {}, kinds: {} });
  const [ruled] = state.choices;
  state.rename(ruled, "Da Lat");
  state.trashLeft("/d/b.pdf", true);

  const added = state.ready({
    folders: [
      { ...trip, files: ["/d/trip.jpg", "/d/plan.pdf"] },
      { name: "IELTS", files: ["/d/a.pdf", "/d/b.pdf"], existing: null, basis: "topic" },
    ],
    ungrouped: [],
    summaries: {},
    kinds: {},
  });

  assert.equal(state.more, null);
  assert.deepEqual(planChoices(state.choices, state.left), [
    { name: "Da Lat", choice: { type: "createHere" }, files: [["/d/trip.jpg", "inFolder"], ["/d/plan.pdf", "inFolder"]] },
    { name: "IELTS", choice: { type: "createHere" }, files: [["/d/a.pdf", "inFolder"]] },
    { name: "Left where they are", choice: { type: "trashAll" }, files: [["/d/b.pdf", "inFolder"]] },
  ]);
  assert.deepEqual(added, [state.choices[1]]);
});

test("copies trashed on their own leave the Plan, and a group left with one copy is a file like any other", () => {
  const paths = ["/d/a.pdf", "/d/x/a.pdf"];
  const group = { size: 1, copies: paths.map((path) => ({ path, modified: 0 })) };
  const state = new ReviewState({ root: "/d", entries: paths.map((path) => ({ path, size: 1, modified: 0 })) }, [group]);
  state.ready({ folders: [{ name: "Docs", files: ["/d/a.pdf"], existing: null, basis: "topic" }], ungrouped: [], summaries: {}, kinds: {} });

  state.copiesTrashed(["/d/x/a.pdf"]);

  assert.deepEqual(state.duplicates, []);
  assert.deepEqual(planChoices(state.choices, state.left), [{ name: "Docs", choice: { type: "createHere" }, files: [["/d/a.pdf", "inFolder"]] }]);
});

test("each pane's approval holds exactly its own Operations, with the button's label", () => {
  const paths = ["/d/a.pdf", "/d/b.pdf", "/d/c.pdf", "/d/d.pdf", "/d/e.pdf", "/d/x/z.pdf", "/d/y/z.pdf"];
  const group = { size: 2048, copies: ["/d/x/z.pdf", "/d/y/z.pdf"].map((path) => ({ path, modified: 0 })) };
  const state = new ReviewState({ root: "/d", entries: paths.map((path) => ({ path, size: 1, modified: 0 })), emptyFolders: ["/d/Old"] }, [group]);
  state.ready({
    folders: [
      { name: "IELTS", files: ["/d/a.pdf", "/d/b.pdf"], existing: null, basis: "topic" },
      { name: "Labs", files: ["/d/c.pdf"], existing: null, basis: "topic" },
    ],
    ungrouped: ["/d/d.pdf", "/d/e.pdf"],
    summaries: {},
    kinds: {},
  });
  state.setFile(state.choices[0], "/d/b.pdf", "trash");
  state.trashLeft("/d/d.pdf", true);

  assert.deepEqual(state.approval("duplicates"), {
    duplicates: [{ kept: "/d/x/z.pdf", trash: ["/d/y/z.pdf"] }],
    folders: [],
    emptied: [],
    blocked: false,
    label: "Trash 1 copy (2.0 KB)",
    count: 1,
  });
  assert.deepEqual(state.approval("folders"), {
    duplicates: [],
    folders: [
      { name: "IELTS", choice: { type: "createHere" }, files: [["/d/a.pdf", "inFolder"], ["/d/b.pdf", "trash"]] },
      { name: "Labs", choice: { type: "createHere" }, files: [["/d/c.pdf", "inFolder"]] },
    ],
    emptied: [],
    blocked: false,
    label: "Move 2 files into 2 folders",
    count: 3,
  });
  assert.deepEqual(state.approval("left"), {
    duplicates: [],
    folders: [{ name: "Left where they are", choice: { type: "trashAll" }, files: [["/d/d.pdf", "inFolder"]] }],
    emptied: [],
    blocked: false,
    label: "Trash 1 file",
    count: 1,
  });
  assert.deepEqual(state.approval("emptied"), { duplicates: [], folders: [], emptied: ["/d/Old"], blocked: false, label: "Trash 1 empty folder", count: 1 });
});

test("once the folders are moved, they leave the Plan and the Duplicates pane shows the Filed Copy where it went", () => {
  const paths = ["/d/a.pdf", "/d/x/a.pdf"];
  const group = { size: 1, copies: paths.map((path) => ({ path, relativePath: path.split("/").slice(2), modified: 0 })) };
  const state = new ReviewState({ root: "/d", entries: paths.map((path) => ({ path, size: 1, modified: 0 })) }, [group]);
  state.ready({ folders: [{ name: "Docs", files: ["/d/a.pdf"], existing: null, basis: "topic" }], ungrouped: [], summaries: {}, kinds: {} });

  state.settled([
    { operationId: "createFolder:/d/Docs", kind: "createFolder", source: "/d/Docs", destination: "/d/Docs" },
    { operationId: "move:a.pdf", kind: "move", source: "/d/a.pdf", destination: "/d/Docs/a.pdf" },
  ]);

  assert.deepEqual(state.choices, []);
  assert.deepEqual(planDuplicates(state.duplicates), [{ kept: "/d/Docs/a.pdf", trash: ["/d/x/a.pdf"] }]);
  assert.deepEqual(state.duplicates[0].group.copies[0].relativePath, ["Docs", "a.pdf"]);

  state.setCopy(state.duplicates[0], "/d/Docs/a.pdf", "trash");
  assert.deepEqual(planDuplicates(state.duplicates), [{ kept: "/d/Docs/a.pdf", trash: ["/d/x/a.pdf"] }]);
});

test("files a cancelled Plan couldn't put back leave the Plan, so a later Run doesn't plan them again", () => {
  const state = twoFolders();

  state.gone(["/d/a.pdf", "/d/c.pdf"]);

  assert.deepEqual(planChoices(state.choices, state.left), [{ name: "IELTS", choice: { type: "createHere" }, files: [["/d/b.pdf", "inFolder"]] }]);
});

function withExistingFolders() {
  const paths = ["/d/a.pdf", "/d/Work/2023/scan.pdf", "/d/Work/notes.txt", "/d/Old/x.pdf"];
  const state = new ReviewState({ root: "/d", entries: paths.map((path) => ({ path, size: 1, modified: 0 })), folders: ["/d/Work", "/d/Old", "/d/Empty"] }, []);
  state.ready({
    folders: [{ name: "Old", files: ["/d/a.pdf"], existing: "/d/Old", basis: "existing" }],
    ungrouped: [],
    summaries: {},
    kinds: {},
  });
  return state;
}

test("Existing Folders leave out those a Suggested Folder adds to, and their marked files join Unsorted's part", () => {
  const state = withExistingFolders();

  const [empty, work] = state.existingFolders();
  assert.deepEqual([empty.name, work.name], ["Empty", "Work"]);
  state.markExisting(state.existingFiles(work), true);

  const approval = state.approval("left");
  assert.equal(approval.count, 2);
  assert.deepEqual(approval.folders[0].files, [
    ["/d/Work/2023/scan.pdf", "inFolder"],
    ["/d/Work/notes.txt", "inFolder"],
  ]);
});

test("an Existing Folder whose files a Session trashed drops out; one that never had files stays", () => {
  const state = withExistingFolders();
  const work = state.existingFolders()[1];

  state.gone(state.existingFiles(work));

  assert.deepEqual(
    state.existingFolders().map((folder) => folder.name),
    ["Empty"],
  );
});

test("merging an Existing Folder and a Suggested Folder into another Existing Folder keeps the merged folder's subfolders", () => {
  const state = withExistingFolders();
  const [empty, work] = state.existingFolders();

  state.merge([work, state.choices[0]], empty);

  assert.deepEqual(
    state.existingFolders().map((folder) => folder.name),
    ["Empty", "Old"],
  );
  assert.deepEqual(state.approval("folders").folders, [
    {
      name: "Empty",
      choice: { type: "addTo", folder: "/d/Empty" },
      files: [
        ["/d/Work/2023/scan.pdf", "inFolder"],
        ["/d/Work/notes.txt", "inFolder"],
        ["/d/a.pdf", "inFolder"],
      ],
      under: [["/d/Work/2023/scan.pdf", ["2023"]]],
    },
  ]);
});

test("an Existing Folder's file moved out goes back into it when left unsorted", () => {
  const state = withExistingFolders();
  const work = state.existingFolders()[1];

  state.move(["/d/Work/notes.txt"], state.choices[0]);
  assert.deepEqual(state.existingFiles(work), ["/d/Work/2023/scan.pdf"]);
  state.move(["/d/Work/notes.txt"], null);

  assert.deepEqual(state.existingFiles(work).sort(), ["/d/Work/2023/scan.pdf", "/d/Work/notes.txt"]);
  assert.equal(state.left.size, 0);
});
