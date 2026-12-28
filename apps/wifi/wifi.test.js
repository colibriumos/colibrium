import assert from "node:assert/strict";
import { test } from "node:test";
import { bars, joinable, short, standing, status } from "./wifi.js";

const home = { name: "Home", strength: .65, security: "password", known: true, joined: true, joining: false };

test("the bar says something only when Wi-Fi is not simply working", () => {
  assert.equal(short(null), "No Wi-Fi");
  assert.equal(short({ on: false, state: "off" }), "Off");
  assert.equal(short({ on: true, state: "joined", name: "Home" }), "");
  assert.equal(short({ on: true, state: "joining", name: "Home" }), "Joining");
  assert.equal(short({ on: true, state: "idle" }), "Not joined");
  for (const state of ["off", "idle", "joining", "joined"]) assert.ok(short({ on: state !== "off", state }).length <= 16);
});

test("one line says where Wi-Fi stands", () => {
  assert.equal(status(null), "This computer has no Wi-Fi");
  assert.equal(status({ on: false, blocked: true, state: "off" }), "Switched off on the computer itself");
  assert.equal(status({ on: false, state: "off" }), "Off");
  assert.equal(status({ on: true, state: "joined", name: "Home" }), "On Home");
  assert.equal(status({ on: true, state: "joining", name: null }), "Joining a network…");
  assert.equal(status({ on: true, state: "idle" }), "Not joined to a network");
});

test("a strength lights one to four bars", () => {
  assert.deepEqual([0, .2, .25, .5, .74, .75, 1].map(bars), [1, 1, 2, 3, 3, 4, 4]);
});

test("a row ends with where the network stands", () => {
  assert.deepEqual(standing(home), ["Connected", "good"]);
  assert.deepEqual(standing({ ...home, joined: false, joining: true }), ["Joining…", ""]);
  assert.deepEqual(standing({ ...home, joined: false }, "Home"), ["Joining…", ""]);
  assert.deepEqual(standing({ ...home, joined: false }), ["Saved", ""]);
  assert.deepEqual(standing({ ...home, joined: false, known: false }), ["", ""]);
  assert.deepEqual(standing({ ...home, joined: false, known: false, security: "open" }), ["Open", "warn"]);
  assert.deepEqual(standing({ ...home, joined: false, security: "enterprise" }), ["Not supported", ""]);
  assert.ok(joinable(home) && joinable({ security: "open" }));
  assert.ok(!joinable({ security: "enterprise" }) && !joinable({ security: "wep" }));
});
