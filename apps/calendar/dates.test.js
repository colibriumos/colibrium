import test from "node:test";
import assert from "node:assert/strict";
import { day, distance, page, shift, week } from "./dates.js";

test("the grid follows the first weekday and includes all six rows", () => {
  for (const first of [0, 1, 6]) {
    for (let m = 0; m < 12; m++) {
      const grid = page(new Date(2028, m, 12), first);
      assert.equal(grid.length, 42);
      assert.equal(grid[0].getDay(), first);
      assert.equal(distance(grid[0], grid.at(-1)), 41);
      assert.equal(grid.filter(d => d.getMonth() === m).length, new Date(2028, m + 1, 0).getDate());
    }
  }
});

test("short months clamp a remembered date and year jumps skip missing leap days", () => {
  const jan = new Date(2028, 0, 31);
  const feb = shift(jan, 1);
  assert.equal(feb.getDate(), 29);
  assert.equal(shift(feb, 1, jan.getDate()).getDate(), 31);
  assert.equal(shift(feb, 12).getDate(), 28);
  assert.equal(shift(jan, -1).getFullYear(), 2027);
  assert.equal(shift(jan, -1).getMonth(), 11);
});

test("relative days count dates across clock changes", () => {
  for (const date of [new Date(2026, 2, 7, 23), new Date(2026, 9, 31, 1)]) {
    assert.equal(distance(date, day(date, 2)), 2);
    assert.equal(distance(day(date, 2), date), -2);
  }
});

test("ISO week numbers cross a year boundary", () => {
  assert.equal(week(new Date(2021, 0, 1)), 53);
  assert.equal(week(new Date(2021, 0, 4)), 1);
  assert.equal(week(new Date(2024, 11, 30)), 1);
});
