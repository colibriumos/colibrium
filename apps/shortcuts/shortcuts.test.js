import assert from "node:assert/strict";
import { test } from "node:test";
import { found, grouped, hint, matches, standing } from "./shortcuts.js";

const all = [
  { keys: "Super + E", does: "Opens Files", group: "Yours", yours: true, app: "files.desktop" },
  { keys: "Super + Space", does: "Shows the launcher", group: "Apps", yours: false },
  { keys: "Super + W", does: "Closes the window", group: "Tiles", yours: false },
  { keys: "Super + G", does: "Opens Gallery", group: "Apps", yours: false },
  { keys: "Volume up", does: "Turns the volume up", group: "Sound", yours: false },
];

test("the box with the keys says what a press on it does", () => {
  assert.equal(hint({ keys: "Super + B" }), "Press to give it other keys");
  assert.equal(hint({ keys: "Super + X", was: "Super + B" }), "Press to give it other keys. The desktop's own: Super + B");
  assert.equal(hint({ keys: "Volume up", fixed: true }), "These keys cannot be changed here");
});

test("shortcuts come in their groups, the person's first", () => {
  const groups = grouped(all);
  assert.deepEqual(groups.map(group => group.group), ["Yours", "Apps", "Tiles", "Sound"]);
  assert.deepEqual(groups[1].rows.map(row => row.does), ["Shows the launcher", "Opens Gallery"]);
  assert.deepEqual(grouped(all.slice(1)).map(group => [group.group, group.rows.length])[0], ["Yours", 0]);
});

test("what is typed is looked for in what a shortcut does, its keys and its group", () => {
  assert.ok(matches(all[1], "launch"));
  assert.ok(matches(all[1], "super space"));
  assert.ok(matches(all[2], "TILES close"));
  assert.ok(!matches(all[2], "open"));
  assert.deepEqual(grouped(all, "open").map(group => [group.group, group.rows.length]), [["Yours", 1], ["Apps", 1]]);
  assert.deepEqual(grouped(all, "nothing like it"), []);
  // The keys of a shortcut, typed any way, find that shortcut alone.
  for (const typed of ["super g", "Super + G", "super+g", " SUPER  +G "]) {
    assert.deepEqual(grouped(all, typed).flatMap(group => group.rows.map(row => row.does)), ["Opens Gallery"], typed);
  }
  assert.equal(grouped(all, "super").flatMap(group => group.rows).length, 4);
});

test("apps are found by name, a name that starts with what was typed first", () => {
  const apps = [{ name: "Profile" }, { name: "Files" }, { name: "Firefox" }, { name: "Gallery" }];
  assert.deepEqual(found(apps, "fi").map(app => app.name), ["Files", "Firefox", "Profile"]);
  assert.deepEqual(found(apps, "").map(app => app.name), ["Files", "Firefox", "Gallery", "Profile"]);
});

test("keys in use say which shortcut holds them", () => {
  assert.deepEqual(standing({ keys: "Super + J", taken: null }), { free: true, text: "Free to use." });
  const used = standing({ keys: "Super + G", taken: { group: "Apps", does: "Opens Gallery" } });
  assert.deepEqual(used, { free: false, text: "In use by “Opens Gallery”, under Apps." });
  assert.equal(standing({ keys: "Super + G", taken: { group: "Other", does: "" } }).text, "Already in use.");
});
