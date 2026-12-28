import assert from "node:assert/strict";
import test from "node:test";
import { CHOICES, TIMES, after, offered, press, words } from "./power.js";

test("locking and sleeping are done at the first press", () => {
  assert.deepEqual(press("lock", ""), { do: "lock" });
  assert.deepEqual(press("sleep", ""), { do: "sleep" });
});

test("a time is said in minutes, hours, or never", () => {
  assert.equal(after(0), "Never");
  assert.equal(after(60), "After 1 minute");
  assert.equal(after(300), "After 5 minutes");
  assert.equal(after(3600), "After 1 hour");
  assert.equal(after(10800), "After 3 hours");
  assert.equal(after(5400), "After 90 minutes");
});

test("a time set by hand is offered beside the usual ones, in its place", () => {
  const lock = TIMES.find(each => each.name === "lock");
  assert.deepEqual(offered(lock, 300), lock.choices);
  assert.deepEqual(offered(lock, 0), lock.choices);
  assert.deepEqual(offered(lock, 240), [60, 120, 240, 300, 600, 900, 1800, 0]);
});

test("what closes programs is asked once before it is done", () => {
  for (const value of ["leave", "restart", "off"]) {
    assert.deepEqual(press(value, ""), { ask: value });
    assert.deepEqual(press(value, value), { do: value });
  }
});

test("a question about one choice is no answer to another", () => {
  assert.deepEqual(press("off", "restart"), { ask: "off" });
  assert.deepEqual(press("restart", "leave"), { ask: "restart" });
});

test("a choice the menu does not have does nothing", () => {
  assert.deepEqual(press("hibernate", ""), {});
  assert.deepEqual(press("", "off"), {});
});

test("a row asked about says what is lost", () => {
  const restart = CHOICES.find(each => each.value === "restart");
  assert.deepEqual(words(restart, ""), { label: "Restart", detail: undefined });
  assert.deepEqual(words(restart, "restart"), { label: "Restart now", detail: "Anything not saved is lost." });
  assert.deepEqual(words(restart, "off"), { label: "Restart", detail: undefined });
});
