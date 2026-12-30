// A live change can arrive while the previous sheet is still loading.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { runInNewContext } = require("node:vm");
const source = readFileSync(require.resolve("../src/relook.js"), "utf8");
const sheets = [];
class Link extends EventTarget {
  constructor(href) {
    super();
    this.href = href;
    this.dataset = {};
  }
  cloneNode() { return new Link(this.href); }
  hasAttribute(name) { return name === "data-pending" && "pending" in this.dataset; }
  after(next) { sheets.splice(sheets.indexOf(this) + 1, 0, next); }
  remove() {
    const index = sheets.indexOf(this);
    if (index >= 0) sheets.splice(index, 1);
  }
}
const document = { querySelectorAll: () => sheets.slice() };
function change() {
  runInNewContext(source, { document, URL, location: { href: "app://desktop/" } });
  return sheets[1];
}
const original = new Link("/desktop.css"), app = new Link("app.css");
sheets.push(original, app);
const old = change(), latest = change();
old.dispatchEvent(new Event("load"));
assert.deepEqual(sheets, [original, latest, app]);
latest.dispatchEvent(new Event("error"));
assert.deepEqual(sheets, [original, app]);
const retry = change();
retry.dispatchEvent(new Event("load"));
assert.deepEqual(sheets, [retry, app]);
assert.equal(retry.hasAttribute("data-pending"), false);
