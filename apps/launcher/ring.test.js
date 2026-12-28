import assert from "node:assert/strict";
import { test } from "node:test";
import { ROOM, ringed, size, starts, turns } from "./ring.js";

const program = name => ({ app: `${name.toLowerCase()}.desktop`, name, program: true });
const installed = [program("Steam"), program("Firefox"), { app: "wifi", name: "Wi-Fi" }, program("Slack"), program("GIMP")];
const running = [
  { start: "s1", program: "steam.desktop" }, { start: "s2", program: "steam.desktop" }, { start: "s3", program: null },
];

test("the ring holds programs by name, and says which run", () => {
  const ring = ringed(installed, running);
  assert.deepEqual(ring.map(each => each.app.name), ["Firefox", "GIMP", "Slack", "Steam"]);
  assert.deepEqual(ring.map(each => each.runs), [false, false, false, true]);
});

test("with more programs than fit, the ones that run stay", () => {
  const ring = ringed(installed, running, 2);
  assert.deepEqual(ring.map(each => each.app.name), ["Firefox", "Steam"]);
  assert.deepEqual(ringed(installed, [], 2).map(each => each.app.name), ["Firefox", "GIMP"]);
  assert.deepEqual(ringed([], running), []);
});

test("a program that only came along is left off, unless it runs", () => {
  const along = { ...program("Console"), chosen: false };
  const all = [...installed, along, { ...program("Editor"), chosen: true }];
  assert.deepEqual(ringed(all, []).map(each => each.app.name), ["Editor", "Firefox", "GIMP", "Slack", "Steam"]);
  const ring = ringed(all, [{ start: "c1", program: "console.desktop" }]);
  assert.deepEqual(ring.map(each => each.app.name), ["Console", "Editor", "Firefox", "GIMP", "Slack", "Steam"]);
});

test("every start of a program is found, and no other", () => {
  assert.deepEqual(starts(running, "steam.desktop"), ["s1", "s2"]);
  assert.deepEqual(starts(running, "slack.desktop"), []);
});

test("programs sit evenly round the bottom of the circle", () => {
  assert.deepEqual(turns(0), []);
  assert.deepEqual(turns(1), [90]);
  assert.deepEqual(turns(3), [109, 90, 71]);
  // Many spread out, the same on both sides, and stay under the flat top.
  const many = turns(11);
  assert.equal(many.length, 11);
  assert.equal(many[0], 175);
  assert.equal(Math.round(many[10]), 5);
  assert.equal(many[5], 90);
});

test("many programs are drawn smaller, so they keep apart", () => {
  assert.equal(size(1, 16, 3.5), 3.5);
  assert.equal(size(8, 16, 3.5), 3.5);
  const small = size(ROOM, 16, 3.5);
  assert.ok(small < 3.5 && small > 3, String(small));
  // The gap between two neighbours stays.
  const [first, next] = turns(ROOM);
  assert.ok((first - next) * Math.PI / 180 * 16 - small > .65);
});
