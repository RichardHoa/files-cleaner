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
  const state = new ReviewState({ root: "/d", entries: paths.map((path) => ({ path, size: 1, modified: 0 })) }, [group]);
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
  state.setEmptied([{ id: "trashFolder:Old", source: "/d/Old", ticked: false, error: null }]);
  state.tickEmptied("trashFolder:Old", true);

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
