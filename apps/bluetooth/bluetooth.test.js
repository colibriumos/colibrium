import assert from "node:assert/strict";
import { test } from "node:test";
import { detail, question, spaced, split, standing, status } from "./bluetooth.js";

const mouse = { id: "d1", name: "Mouse", kind: "mouse", paired: true, connected: true, battery: .35, strength: null };
const buds = { id: "d2", name: "Buds", kind: "audio", paired: true, connected: false, battery: null, strength: null };
const lamp = { id: "d3", name: "Lamp", kind: "other", paired: false, connected: false, battery: null, strength: .6 };

test("one line says where Bluetooth stands", () => {
  assert.equal(status(null), "This computer has no Bluetooth");
  assert.equal(status({ on: false, blocked: true, devices: [] }), "Switched off on the computer itself");
  assert.equal(status({ on: false, devices: [] }), "Off");
  assert.equal(status({ on: true, name: "desk", devices: [buds] }), "Seen by others as desk");
  assert.equal(status({ on: true, name: "", devices: [] }), "On");
  assert.equal(status({ on: true, name: "desk", devices: [mouse, buds] }), "Connected to Mouse");
  assert.equal(status({ on: true, name: "desk", devices: [mouse, { ...buds, connected: true }] }), "2 devices connected");
});

test("the person's own devices are kept apart from what a search heard", () => {
  const { mine, nearby } = split([mouse, buds, lamp]);
  assert.deepEqual(mine.map(device => device.name), ["Mouse", "Buds"]);
  assert.deepEqual(nearby.map(device => device.name), ["Lamp"]);
});

test("a row says what its device is doing", () => {
  assert.equal(standing(mouse, ""), "");
  assert.equal(standing(buds, "d2"), "Connecting…");
  assert.equal(standing(lamp, "d3"), "Pairing…");
  assert.equal(detail(mouse), "Connected · 35%");
  assert.equal(detail({ ...mouse, battery: null }), "Connected");
  assert.equal(detail({ ...buds, battery: .8 }), "Battery 80%");
  assert.equal(detail(buds), "");
});

test("a code is read in two halves, and asked about in the device's name", () => {
  assert.equal(spaced("012345"), "012 345");
  assert.equal(spaced("0000"), "0000");
  const confirm = question({ name: "Phone", code: "012345", how: "confirm" });
  assert.equal(confirm.yes, "It matches");
  assert.match(confirm.text, /Phone shows the same code/);
  const type = question({ name: "Keys", code: "012345", how: "type" });
  assert.equal(type.yes, "");
  assert.match(type.text, /Type this code on Keys/);
});
