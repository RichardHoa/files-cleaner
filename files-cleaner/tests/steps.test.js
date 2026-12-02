import assert from "node:assert/strict";
import { test } from "node:test";
import { scanTimeLeft, stepFlow } from "../src/main.js";

const ROOT = "/Users/me/Downloads";
const groups = [{ size: 4, copies: [{ path: `${ROOT}/a.pdf` }, { path: `${ROOT}/Old/a.pdf` }] }];

function setup(open = []) {
  const calls = [];
  const api = {
    scan: async (scanRoot, onProgress) => {
      calls.push(["scan", scanRoot]);
      onProgress({ found: 1, folders: 1, skipped: 0, current: `${scanRoot}/a.pdf` });
      return { root: scanRoot, entries: [{ name: "a.pdf" }] };
    },
    findDuplicates: async (scanRoot, onProgress) => {
      calls.push(["findDuplicates"]);
      onProgress({ phase: "comparing", finished: 0, total: 2, current: `${ROOT}/a.pdf` });
      return groups;
    },
  };
  const nav = {
    review: (result, duplicates) => calls.push(["review", result, duplicates]),
    scans: () => open,
    scanStarted: () => {},
    endScan: () => {},
  };
  return { calls, steps: stepFlow(api, nav, () => 0, "/") };
}

test("picking a folder scans it once, finds its duplicates, then shows the review", async () => {
  const { calls, steps } = setup();
  const progress = [];

  await steps.scanFolder(ROOT, (line) => progress.push(line));

  assert.deepEqual(calls, [["scan", ROOT], ["findDuplicates"], ["review", { root: ROOT, entries: [{ name: "a.pdf" }] }, groups]]);
  assert.equal(progress.length, 2, "the scan and the duplicate search each report their progress");
});

test("a failed scan shows no review and rejects for the screen to show", async () => {
  const calls = [];
  const steps = stepFlow(
    { scan: async () => Promise.reject({ message: "Folder not found" }), findDuplicates: async () => groups },
    { review: () => calls.push("review"), scans: () => [], scanStarted: () => {}, endScan: () => calls.push("endScan") },
    () => 0,
    "/",
  );

  await assert.rejects(steps.scanFolder(ROOT, () => {}), { message: "Folder not found" });
  assert.deepEqual(calls, ["endScan"]);
});

test("a second scan of a folder inside an open Scan's root is refused, naming that Scan", async () => {
  const { calls, steps } = setup([{ root: ROOT, name: "Downloads", stage: "reading" }]);

  await assert.rejects(steps.scanFolder(`${ROOT}/Old`, () => {}), { message: "Downloads is already being scanned" });
  assert.deepEqual(calls, [], "nothing is scanned");
});

test("the time left comes from the pace of the current phase, without sizes or file names", () => {
  let time = 0;
  const estimate = scanTimeLeft(() => time);

  assert.equal(estimate({ phase: "checking", finished: 0, total: 4e9, current: `${ROOT}/a.mov` }), "Estimating time left…");
  time = 60_000;
  assert.equal(estimate({ phase: "checking", finished: 1e9, total: 4e9, current: `${ROOT}/b.mov` }), "About 3 min left");
});
