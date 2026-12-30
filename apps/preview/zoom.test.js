import assert from "node:assert/strict";
import { test } from "node:test";
import { STEPS, fit, percent, readingPage, short, step, turned, under } from "./zoom.js";

test("the buttons step to the next size, also from a size between two steps", () => {
  assert.equal(step(1, 1), 1.25);
  assert.equal(step(1, -1), 0.75);
  assert.equal(step(0.4, 1), 0.5);
  assert.equal(step(0.4, -1), 0.33);
  assert.equal(step(8, 1), 8);
  assert.equal(step(0.1, -1), 0.1);
  // A step that is next to the size it starts from is passed over.
  assert.equal(step(0.676, -1), 0.5);
  assert.equal(step(0.66, 1), 0.75);
  // A size a hair off a step is that step.
  assert.equal(step(0.999, 1), 1.25);
  assert.equal(step(1.001, -1), 0.75);
});

test("a wheel never turns past the smallest or the largest size", () => {
  assert.equal(turned(1, 1.1), 1.1);
  assert.equal(turned(7.9, 2), STEPS.at(-1));
  assert.equal(turned(0.11, 0.5), STEPS[0]);
});

test("a thing fits its room and is not made larger than it is", () => {
  assert.equal(fit(2000, 1000, { width: 1000, height: 1000 }), 0.5);
  assert.equal(fit(1000, 2000, { width: 1000, height: 1000 }), 0.5);
  assert.equal(fit(100, 100, { width: 1000, height: 1000 }), 1);
  assert.equal(fit(100, 100, { width: 1000, height: 1000 }, 1.25), 1.25);
  // Nothing to measure yet: its own size.
  assert.equal(fit(0, 0, { width: 1000, height: 1000 }), 1);
  assert.equal(fit(100, 100, { width: 0, height: 0 }), 1);
});

test("a size reads as a percentage", () => {
  assert.equal(percent(0.67), "67%");
  assert.equal(percent(1), "100%");
});

test("a long name keeps its ending", () => {
  assert.equal(short("holiday.png"), "holiday.png");
  const long = short(`${"a".repeat(80)}-final.pdf`);
  assert.equal([...long].length, 44);
  assert.ok(long.endsWith("-final.pdf"));
  assert.ok(long.includes("…"));
});

test("the page under a place is the last one that begins at or above it", () => {
  const tops = [0, 100, 200, 300];
  assert.equal(under(tops, 0), 0);
  assert.equal(under(tops, 99), 0);
  assert.equal(under(tops, 100), 1);
  assert.equal(under(tops, 250), 2);
  assert.equal(under(tops, 9999), 3);
  assert.equal(under([0], 50), 0);
});

test("a short first or last page remains reachable when several pages fit", () => {
  const tops = [12, 222, 432, 642, 852];
  assert.equal(readingPage(tops, 0, 560, 1064), 1);
  assert.equal(readingPage(tops, 200, 560, 1064), 3);
  assert.equal(readingPage(tops, 504, 560, 1064), 5);
  assert.equal(readingPage(tops, 0, 1200, 1200), 1);
});
