import assert from "node:assert/strict";
import { found, grouped } from "./find.js";

const apps = [
  { app: "wifi", name: "Wi-Fi", kind: "settings", about: "Join a network, forget one, turn Wi-Fi off",
    words: ["network", "internet", "wireless", "wifi"] },
  { app: "display", name: "Display", kind: "settings", about: "Brightness, text size, scale and where each monitor sits",
    words: ["monitor", "screen", "text size", "refresh rate"] },
  { app: "monitor", name: "Monitor", kind: "app", about: "The processor and memory in use", words: ["cpu", "memory"] },
  { app: "sound", name: "Sound", kind: "settings", about: "Volume and mute", words: ["volume", "audio"] },
  { app: "beekeeper-studio.desktop", name: "Beekeeper Studio", about: "An SQL editor for networked databases" },
  { app: "plain.desktop", name: "Plain" },
];
const ids = typed => found(apps, typed).map(app => app.app);

// Nothing typed lists everything, in the order it came.
assert.deepEqual(ids(""), apps.map(app => app.app));
assert.deepEqual(ids("   "), apps.map(app => app.app));
// A name is found from its start, in any case.
assert.deepEqual(ids("wi"), ["wifi"]);
assert.deepEqual(ids("SOU"), ["sound"]);
// What an app is for finds it though its name does not say so.
assert.deepEqual(ids("volume"), ["sound"]);
assert.deepEqual(ids("internet"), ["wifi"]);
// A name comes before an app that only lists the word.
assert.deepEqual(ids("monitor"), ["monitor", "display"]);
// A listed word comes before a word in the line about an app.
assert.deepEqual(ids("netw"), ["wifi", "beekeeper-studio.desktop"]);
// A later word of a name, and a later word of a listed phrase.
assert.deepEqual(ids("studio"), ["beekeeper-studio.desktop"]);
assert.deepEqual(ids("size"), ["display"]);
assert.deepEqual(ids("rate"), ["display"]);
// Every word typed has to fit.
assert.deepEqual(ids("text size"), ["display"]);
assert.deepEqual(ids("text volume"), []);
// The middle of a name still finds it, after everything better.
assert.deepEqual(ids("isp"), ["display"]);
// The middle of a word about an app does not: "or" is not "monitor" or "processor".
assert.deepEqual(ids("ocessor"), []);
// An app that says nothing about itself is found by its name alone.
assert.deepEqual(ids("plain"), ["plain.desktop"]);
assert.deepEqual(ids("zzz"), []);
// The list given is not changed.
assert.equal(apps[0].app, "wifi");
// With nothing typed the settings come after the rest, each group in the order it came.
assert.deepEqual(grouped(apps).map(([name, inside]) => [name, inside.map(app => app.app)]), [
  ["Apps", ["monitor", "beekeeper-studio.desktop", "plain.desktop"]],
  ["Settings", ["wifi", "display", "sound"]],
]);
assert.deepEqual(grouped(apps.filter(app => app.kind === "settings")).map(([name]) => name), ["Settings"]);
assert.deepEqual(grouped([]), []);
console.log("launcher: find ok");
