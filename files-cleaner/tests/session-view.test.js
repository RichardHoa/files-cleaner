import assert from "node:assert/strict";
import { test } from "node:test";
import { PAGE_SIZE, paging, selectedFile, visibleFiles } from "../src/shared/format.js";
import { actionFor, groupByState, paneSentence, reasonLine, sessionHeading, sessionLead, whereNow } from "../src/screens/session/session.js";

function op(path, state = "done", { size = 0, note = null } = {}) {
  const relativePath = path.split("/");
  return { id: `trash:${path}`, kind: "trash", inSystemTrash: true, relativePath, size, state, note };
}

test("each state goes into its group, in a fixed order, and empty groups are left out", () => {
  const ops = ["started", "undone", "failed", "done", "skipped", "unrecoverable"].map((state) => op(`${state}.txt`, state));
  const groups = groupByState(ops).map((g) => [g.group, g.operations.map((o) => o.state)]);
  assert.deepEqual(groups, [
    ["trashed", ["done"]],
    ["undone", ["undone"]],
    ["attention", ["started", "failed", "skipped", "unrecoverable"]],
  ]);
  assert.deepEqual(
    groupByState([op("a.txt", "undone")]).map((g) => g.group),
    ["undone"],
  );
  assert.deepEqual(groupByState([]), []);
});

const many = (n, state, prefix = state) => Array.from({ length: n }, (_, i) => op(`${prefix}/${i}.txt`, state));

test("the heading says what moved, and keeps up as files are undone", () => {
  assert.equal(sessionHeading([...many(3, "done"), op("x.txt", "skipped")], "completed"), "3 trashed");
  assert.equal(sessionHeading([...many(2, "done"), ...many(1, "undone")], "partlyUndone"), "1 of 3 files undone");
  assert.equal(sessionHeading(many(3, "undone"), "undone"), "All 3 files are back");
});

test("a Session that stopped part-way says how far it got", () => {
  const ops = [...many(2, "done"), op("x.txt", "skipped"), op("y.txt", "started")];
  assert.equal(sessionHeading(ops, "crashed"), "Stopped after 2 of 4 files");
});

test("one file is singular", () => {
  assert.equal(sessionHeading([op("a.txt")], "completed"), "1 trashed");
  assert.equal(sessionHeading([op("a.txt", "undone")], "undone"), "All 1 file is back");
  assert.equal(sessionHeading([op("a.txt", "started")], "crashed"), "Stopped after 0 of 1 file");
});

test("the pane says where a moved file is, and where an undone one is", () => {
  assert.equal(paneSentence(op("Zoom/a.mp4"), "Downloads", "/"), "In the Trash.");
  assert.equal(paneSentence(op("Zoom/a.mp4"), "Downloads", "\\"), "In the Recycle Bin.");
  assert.equal(paneSentence(op("Zoom/a.mp4", "undone"), "Downloads"), "Back in Zoom/.");
  assert.equal(paneSentence(op("a.mp4", "undone"), "Downloads"), "Back in Downloads/.");
});

test("the pane adds why the last Undo or Move again didn't happen", () => {
  const note = "Zoom/a.mp4 already exists";
  assert.equal(
    paneSentence(op("Zoom/a.mp4", "done", { note }), "Downloads", "/"),
    "In the Trash. Not undone: Zoom/a.mp4 already exists",
  );
  assert.equal(paneSentence(op("Zoom/a.mp4", "undone", { note }), "Downloads"), "Back in Zoom/. Not moved again: Zoom/a.mp4 already exists");
});

test("under Needs attention, the pane says what happened, and why when it is known", () => {
  const note = "It no longer exists";
  assert.equal(paneSentence(op("a.txt", "skipped", { note }), "Downloads"), "Skipped: It no longer exists");
  assert.equal(paneSentence(op("a.txt", "failed", { note }), "Downloads"), "Failed: It no longer exists");
  assert.equal(paneSentence(op("a.txt", "unrecoverable", { note }), "Downloads"), "Couldn't be recovered: It no longer exists");
  assert.equal(paneSentence(op("a.txt", "started"), "Downloads"), "Stopped before this file finished.");
  assert.equal(paneSentence(op("a.txt", "skipped"), "Downloads"), "Skipped.");
});

const paths = (ops) => ops.map((o) => o.relativePath.join("/"));

test("a group's files are searched and sorted with the Plan's functions, with no Show filter", () => {
  const ops = [op("Zoom/call.mp4", "done", { size: 5 }), op("Photos/IMG_1.jpg", "done", { size: 900 }), op("notes.txt", "done", { size: 5 })];
  assert.deepEqual(paths(visibleFiles(ops, { query: "", sort: "size" })), ["Photos/IMG_1.jpg", "Zoom/call.mp4", "notes.txt"]);
  assert.deepEqual(paths(visibleFiles(ops, { query: "zoom", sort: "size" })), ["Zoom/call.mp4"]);
  assert.deepEqual(paths(visibleFiles(ops, { query: "", sort: "folder" })), ["notes.txt", "Photos/IMG_1.jpg", "Zoom/call.mp4"]);
  assert.deepEqual(visibleFiles(ops, { query: "nothing", sort: "name" }), []);
});

test("a long group is paged with the Plan's paging", () => {
  const ops = many(PAGE_SIZE * 2 + 3, "done");
  const files = visibleFiles(ops, { query: "", sort: "name" });
  assert.deepEqual(paging(files.length, PAGE_SIZE), { shown: PAGE_SIZE, more: PAGE_SIZE });
  assert.deepEqual(paging(files.length, PAGE_SIZE * 2), { shown: PAGE_SIZE * 2, more: 3 });
});

test("when search hides the selected file, the first file still shown is selected", () => {
  const ops = [op("Zoom/call.mp4"), op("Zoom/notes.txt"), op("other.pdf")];
  const shown = visibleFiles(ops, { query: "zoom", sort: "name" });
  assert.equal(selectedFile(shown, "trash:other.pdf"), shown[0]);
  assert.equal(selectedFile(shown, "trash:Zoom/notes.txt").id, "trash:Zoom/notes.txt");
});

function movedOp(kind, path, destination, state = "done") {
  const relativePath = path.split("/");
  return { id: `${kind}:${path}`, kind, relativePath, destination, size: 0, state, note: null };
}

test("an older Session's Trash is named by the folder it went to, not the System Trash", () => {
  const old = { ...movedOp("trash", "a.mp4", "/r/Files Cleaner Trash/S/a.mp4"), inSystemTrash: false };
  assert.equal(paneSentence(old, "r", "/"), "In /r/Files Cleaner Trash/S.");
  assert.equal(sessionHeading([old], "completed"), "1 moved");
});

test("the lead says files can be undone until the System Trash is emptied, if any went there", () => {
  assert.equal(sessionLead([op("a.txt")], "/"), "Undo anytime until the Trash is emptied");
  assert.equal(sessionLead([movedOp("move", "a.pptx", "/r/a.pptx")], "/"), "Undo anytime");
});

test("the pane says where a file moved out of the Scan Root is, and what happened to a created folder", () => {
  assert.equal(paneSentence(movedOp("move", "a.pptx", "/Users/me/Study/a.pptx"), "Downloads", "/"), "In /Users/me/Study.");
  assert.equal(paneSentence(movedOp("move", "a.pptx", "C:\\Study\\a.pptx"), "Downloads", "\\"), "In C:\\Study.");
  assert.equal(paneSentence(movedOp("createFolder", "Study", "/r/Study"), "Downloads"), "Created by this Session.");
  assert.equal(paneSentence(movedOp("createFolder", "Study", "/r/Study", "undone"), "Downloads"), "Removed again.");
});

const moveOp = (path, state = "done") => ({ ...op(path, state), id: `move:${path}`, kind: "move", inSystemTrash: false, destination: `/d/Sorted/${path}` });

test("moved and trashed files are grouped apart, and the heading counts each", () => {
  const ops = [moveOp("a.pdf"), moveOp("b.pdf"), op("c.zip"), { ...moveOp("Sorted"), kind: "createFolder" }];
  assert.deepEqual(
    groupByState(ops).map((g) => [g.group, g.operations.length]),
    [
      ["moved", 3],
      ["trashed", 1],
    ],
  );
  assert.equal(sessionHeading(ops, "completed"), "2 moved, 1 trashed, 1 folder created");
  assert.equal(sessionHeading([op("c.zip"), op("d.zip")], "completed"), "2 trashed");
});

test("under Needs attention, skipped and failed files can be tried again and shown; one stopped part-way can only be shown", () => {
  const attention = (state) => ({ ...moveOp("a.pdf", state), source: "/d/a.pdf" });
  for (const state of ["skipped", "failed"]) {
    assert.equal(actionFor(attention(state)), "retry");
    assert.equal(whereNow(attention(state)), "/d/a.pdf");
  }
  assert.equal(actionFor(attention("started")), null);
  assert.equal(whereNow(attention("started")), "/d/a.pdf");
});

test("the pane says why a duplicate was trashed, and nothing for a Session from before Reasons", () => {
  const kept = { type: "duplicate", kept: ["Documents", "Taxes", "2024.pdf"] };
  assert.equal(reasonLine({ ...op("a.pdf"), reason: kept }), "Duplicate: the kept copy is in Documents/Taxes/2024.pdf");
  assert.equal(reasonLine(op("a.pdf")), null);
});
