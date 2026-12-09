import assert from "node:assert/strict";
import { test } from "node:test";
import { describeEstimate, readingEstimate, readingNeedsAsking, updatedAverage } from "../src/screens/review/reading.js";

test("with no history, the time left is 4 s × the files left", () => {
  assert.deepEqual(readingEstimate({ average: null, total: 30, finished: 0, elapsed: 0 }), { perFile: 4, left: 120 });
  assert.deepEqual(readingEstimate({ average: null, total: 30, finished: 2, elapsed: 8 }), { perFile: 4, left: 112 });
});

test("the countdown goes on until the folders are shown, through the last pass", () => {
  assert.deepEqual(readingEstimate({ average: 4, total: 5, finished: 5, elapsed: 15 }), { perFile: 3.5, left: 2.5 });
});

test("a finished run updates the stored average", () => {
  assert.equal(updatedAverage(null, { seconds: 100, files: 20 }), 5);
  assert.equal(updatedAverage(4, { seconds: 120, files: 20 }), 5);
});

test("reading is asked about only when it takes over 5 minutes, at 4 s a file with no history", () => {
  assert.equal(readingNeedsAsking({ average: null, toRead: 75 }), false);
  assert.equal(readingNeedsAsking({ average: null, toRead: 76 }), true);
  assert.equal(readingNeedsAsking({ average: 1, toRead: 300 }), false);
});

test("the estimate tells the time left and so far, then the pace and where the guess comes from", () => {
  assert.deepEqual(describeEstimate({ average: null, total: 300, finished: 0, elapsed: 20 }, "Mac"), [
    "About 20 min left · under a minute so far",
    "About 4 s per file · first read on this Mac, so this is a rough guess",
  ]);
  assert.deepEqual(describeEstimate({ average: 6, total: 100, finished: 2, elapsed: 70 }, "Mac"), [
    "About 9 min left · 1 min so far",
    "About 6 s per file · based on your past reads on this Mac",
  ]);
  assert.deepEqual(describeEstimate({ average: 4, total: 100, finished: 45, elapsed: 200 }, "Mac"), [
    "About 4 min left · 3 min so far",
    "About 4 s per file · based on this read and your past ones",
  ]);
});
