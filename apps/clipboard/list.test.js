import assert from "node:assert/strict";
import test from "node:test";
import { ago, found, icon, label, numbered, stepped } from "./list.js";

const text = (text, time = 0) => ({ id: text, kind: "text", text, time });
const picture = { id: "p", kind: "picture", width: 600, height: 450, time: 0, picture: "/desktop/clip/p" };

test("a time is said in as few letters as a row has room for", () => {
  const now = 100 * 3600000;
  assert.equal(ago(now - 20000, now), "now");
  assert.equal(ago(now - 60000, now), "1 min");
  assert.equal(ago(now - 59 * 60000, now), "59 min");
  assert.equal(ago(now - 60 * 60000, now), "1 h");
  assert.equal(ago(now - 23 * 3600000, now), "23 h");
  assert.equal(ago(now - 49 * 3600000, now), "2 d");
  // A clock set back never gives a time that has not come yet.
  assert.equal(ago(now + 5000, now), "now");
});

test("a row reads the text, or how large the picture is", () => {
  assert.equal(label(text("Flour, eggs")), "Flour, eggs");
  assert.equal(label(picture), "Picture, 600 × 450");
  assert.equal(icon(picture), "image");
  assert.equal(icon(text("https://wiki.archlinux.org/title/Hyprland")), "link");
  assert.equal(icon(text("see https://example.org for more")), "text");
  assert.equal(icon(text("Flour, eggs")), "text");
});

test("a search keeps the order and does not look at case", () => {
  const clips = [text("Meeting on Thursday"), picture, text("npm run build"), text("thursday list")];
  assert.deepEqual(found(clips, ""), clips);
  assert.deepEqual(found(clips, "  "), clips);
  assert.deepEqual(found(clips, "THURS").map(clip => clip.id), ["Meeting on Thursday", "thursday list"]);
  assert.deepEqual(found(clips, "pict"), [picture]);
  assert.deepEqual(found(clips, "600"), [picture]);
  assert.deepEqual(found(clips, "nothing like it"), []);
});

test("past the last row comes the first", () => {
  assert.equal(stepped(0, 1, 3), 1);
  assert.equal(stepped(2, 1, 3), 0);
  assert.equal(stepped(0, -1, 3), 2);
  assert.equal(stepped(0, 1, 0), 0);
});

test("the number keys are the first nine rows", () => {
  assert.equal(numbered("1"), 0);
  assert.equal(numbered("9"), 8);
  assert.equal(numbered("0"), -1);
  assert.equal(numbered("a"), -1);
  assert.equal(numbered("10"), -1);
});
