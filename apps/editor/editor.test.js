// Run with: node apps/editor/editor.test.js
import assert from "node:assert/strict";
import test from "node:test";
import * as json from "./json.js";
import { hex, light, over, parse, theme } from "./look.js";
import { language, marked, prose, short } from "./names.js";

test("a name says its language where the editor's list does not", () => {
  assert.equal(language("Cargo.toml"), "ini");
  assert.equal(language("sshd.conf"), "ini");
  assert.equal(language("clbr-host.service"), "ini");
  assert.equal(language(".env"), "ini");
  assert.equal(language(".env.local"), "ini");
  assert.equal(language("app.json"), "json");
  assert.equal(language("settings.JSONC"), "json");
  assert.equal(language("PKGBUILD"), "shell");
  assert.equal(language(".bashrc"), "shell");
  assert.equal(language("prompt.zsh"), "shell");
  // The rest is left to the editor's own list of endings.
  for (const known of ["main.rs", "app.js", "notes.md", "notes.txt", "style.css", "Makefile", "README"]) {
    assert.equal(language(known), null, known);
  }
  // A name is never looked up among what every object has.
  assert.equal(language("constructor"), null);
  assert.equal(language("a.toString"), null);
});

test("a first line says what runs a file with no ending", () => {
  assert.equal(language("run", "#!/bin/sh"), "shell");
  assert.equal(language("run", "#!/usr/bin/env bash"), "shell");
  assert.equal(language("run", "#! /usr/bin/env -S python3 -u"), "python");
  assert.equal(language("run", "#!/usr/bin/python3.12"), "python");
  assert.equal(language("tool", "#!/usr/bin/env node"), "javascript");
  assert.equal(language("tool", "#!/usr/bin/lua5.4"), "lua");
  assert.equal(language("tool", "#!/opt/shiny/bin/thing"), null);
  assert.equal(language("tool", "# not a first line of that kind: bash"), null);
  // An ending the list has a language for is not overruled.
  assert.equal(language("build.toml", "#!/bin/sh"), "ini");
  // A folder named like a program does not count: the program does.
  assert.equal(language("tool", "#!/home/python/bin/thing"), null);
});

test("sentences wrap and code does not", () => {
  assert.ok(prose("plaintext") && prose("markdown"));
  assert.ok(!prose("javascript") && !prose("ini"));
});

test("a long name keeps its ending", () => {
  assert.equal(short("notes.txt"), "notes.txt");
  const long = short(`${"a".repeat(80)}.config.json`, 30);
  assert.equal([...long].length, 30);
  assert.ok(long.endsWith("onfig.json") && long.includes("…"));
});

test("the mark before UTF-8 text is told from text", () => {
  assert.ok(marked(new Uint8Array([0xef, 0xbb, 0xbf, 0x61])));
  assert.ok(!marked(new Uint8Array([0x61, 0xef, 0xbb, 0xbf])));
  assert.ok(!marked(new Uint8Array([])));
});

test("a colour is read as the page computes it", () => {
  assert.deepEqual(parse("rgb(255, 0, 51)"), [1, 0, 0.2, 1]);
  assert.deepEqual(parse("rgba(235, 235, 245, 0.76)").map(part => +part.toFixed(3)), [0.922, 0.922, 0.961, 0.76]);
  assert.deepEqual(parse("rgb(0 0 0 / 0.5)"), [0, 0, 0, 0.5]);
  assert.deepEqual(parse("color(srgb 0.5 0.25 1 / 0.3)"), [0.5, 0.25, 1, 0.3]);
  assert.deepEqual(parse("color(srgb 1 1 1)"), [1, 1, 1, 1]);
  for (const other of ["oklab(0.5 0.1 0.1)", "red", "", "rgb(a, b, c)"]) assert.equal(parse(other), null, other);
  assert.equal(hex([1, 0, 0.2, 1]), "#ff0033ff");
  assert.equal(hex([1, 1, 1, 0.5], 0.5), "#ffffff40");
  assert.equal(hex([2, -1, 0]), "#ff0000ff");
  assert.deepEqual(over([1, 1, 1], [0, 0, 0], 0.25), [0.25, 0.25, 0.25]);
  assert.ok(light([1, 1, 1]) > 0.99 && light([0, 0, 0]) === 0);
});

test("the theme is made of the look's colours and nothing else", () => {
  const dark = { ink: [0.93, 0.93, 0.94, 1], quiet: [0.92, 0.92, 0.96, 0.76], ground: [0.06, 0.06, 0.07, 1], accent: [0.96, 0.33, 0.23, 1], good: [0.38, 0.83, 0.54, 1], warn: [0.95, 0.76, 0.31, 1], danger: [1, 0.42, 0.38, 1], glint: [0.98, 0.91, 0.77, 1] };
  const made = theme(dark);
  assert.equal(made.base, "vs-dark");
  assert.equal(theme({ ...dark, ink: dark.ground, ground: dark.ink }).base, "vs");
  // The text has no ground of its own.
  assert.equal(made.colors["editor.background"], "#00000000");
  for (const [name, colour] of Object.entries(made.colors)) assert.match(colour, /^#[0-9a-f]{8}$/, name);
  // A word's colour is six figures: the editor drops how much of it shows.
  for (const rule of made.rules) if (rule.foreground) assert.match(rule.foreground, /^[0-9a-f]{6}$/, rule.token);
  assert.equal(made.rules.find(rule => rule.token === "keyword").foreground, hex(dark.accent).slice(1, 7));
  assert.equal(made.inherit, false);
  // A comment is quieter than the text and still lighter than the ground.
  const shade = name => light(parse(`rgb(${made.rules.find(rule => rule.token === name).foreground.match(/../g).map(part => parseInt(part, 16)).join(", ")})`));
  assert.ok(shade("comment") < shade("") && shade("comment") > light(dark.ground));
  // What floats over the text is nearly solid whatever the ground lets through.
  const thin = theme({ ...dark, ground: [0.06, 0.06, 0.07, 0.2] });
  assert.equal(thin.colors["menu.background"], made.colors["menu.background"]);
  assert.ok(parseInt(made.colors["menu.background"].slice(7), 16) > 240);
});

test("JSON is coloured by rules that are whole", () => {
  const states = Object.keys(json.language.tokenizer);
  for (const [state, rules] of Object.entries(json.language.tokenizer)) {
    for (const [match, token, next] of rules) {
      assert.ok(match instanceof RegExp && typeof token === "string", state);
      if (next && next !== "@pop") assert.ok(states.includes(next.slice(1)), next);
    }
  }
  const [key] = json.language.tokenizer.root;
  assert.ok(key[0].test('"name": 1') && !key[0].test('"name", 1'));
  assert.ok(json.about.extensions.includes(".json"));
});
