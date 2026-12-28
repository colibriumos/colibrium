import assert from "node:assert/strict";
import { test } from "node:test";
import { choices, detail, held, split } from "./running.js";

const steam = { start: "s1", program: "steam.desktop", name: "Steam", background: true, memory: 3_275_751_424 };
const slack = { start: "s2", program: "slack.desktop", name: "Slack", background: false, memory: 549_453_824 };

test("memory is written as the bar writes it", () => {
  assert.equal(held(549_453_824), "524 MiB");
  assert.equal(held(3_275_751_424), "3.1 GiB");
  assert.equal(held(1), "1 MiB");
  assert.equal(held(0), "");
  assert.equal(held(undefined), "");
});

test("one line says what a program holds", () => {
  assert.equal(detail(steam), "3.1 GiB");
  assert.equal(detail(slack), "524 MiB");
  assert.equal(detail({ background: true, memory: 0 }), "");
});

test("the programs in the background are told from the rest", () => {
  assert.deepEqual(split([steam, slack]), { hidden: [steam], shown: [slack] });
  assert.deepEqual(split([]), { hidden: [], shown: [] });
});

test("a program's item offers to open it and to close it", () => {
  assert.deepEqual(choices(steam).map(each => each.label), ["Open", "Quit"]);
  // One that was removed since it started cannot be opened again.
  assert.deepEqual(choices({ ...steam, program: null }).map(each => each.value), ["quit"]);
});
