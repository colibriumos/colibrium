// Exercise the public SDK with two isolated page globals and a mock Rust transport.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
const source = readFileSync(new URL("../src/desktop.js", import.meta.url), "utf8");
const url = "data:text/javascript;base64," + Buffer.from(source).toString("base64");
const listeners = new Set();
const values = new Map();
const next = () => new Promise(resolve => setImmediate(resolve));
globalThis.document = Object.assign(new EventTarget(), { hidden: true });
globalThis.location = { pathname: "/desktop/backend.html" };
globalThis.fetch = async (path, options) => {
  const action = path.slice("/desktop/".length);
  const input = options.body && JSON.parse(options.body);
  if (action === "watch/events") {
    return new Response(new ReadableStream({
      start(controller) {
        listeners.add(controller);
        options.signal.addEventListener("abort", () => {
          listeners.delete(controller);
          controller.close();
        });
      }
    }));
  }
  if (action === "events.emit") {
    for (const to of listeners) {
      to.enqueue(new TextEncoder().encode(JSON.stringify({ value: input }) + "\n"));
    }
  } else if (action === "storage.get") return Response.json(values.get(input.key) ?? null);
  else if (action === "storage.set") values.set(input.key, input.value);
  else if (action === "storage.remove") values.delete(input.key);
  else return Response.json({ error: "NotAllowedError", message: "Off" }, { status: 403 });
  return Response.json(null);
};

const backend = await import(url + "#backend");
const page = await import(url + "#page");
const ping = backend.events.on("ping", value => backend.events.emit("pong", value + 1));
assert.equal(listeners.size, 1);
document.hidden = false;
location.pathname = "/index.html";
const replies = [];
const pong = page.events.on("pong", value => replies.push(value));
const other = page.events.on("ignored", () => assert.fail("Wrong channel"));
assert.equal(listeners.size, 2);
await page.events.emit("ping", 41);
await page.events.emit("ping", 41);
await next();
assert.deepEqual(replies, [42, 42]);
await backend.storage.set("inbox", ["example"]);
assert.deepEqual(await page.storage.get("inbox"), ["example"]);
await page.storage.remove("inbox");
assert.equal(await backend.storage.get("inbox"), null);
await assert.rejects(backend.system.stats(), { name: "NotAllowedError" });
ping();
pong();
other();
await next();
assert.equal(listeners.size, 0);
console.log("backend: shared API, event delivery and cleanup ok");
