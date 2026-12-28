// The desktop's own app. Plain web code with no build step.
import { access, watch } from "/desktop.js";

const get = id => document.getElementById(id);

// Sections
const buttons = [...document.querySelectorAll("nav button")];
function show(name) {
  for (const button of buttons) button.setAttribute("aria-pressed", button.dataset.show === name);
  for (const section of document.querySelectorAll("main section")) section.hidden = section.id !== name;
  if (name === "access") test();
}
for (const button of buttons) button.addEventListener("click", () => show(button.dataset.show));

// This tile. The compositor chooses the size, so the app reports and adapts.
const narrow = matchMedia("(max-width: 1099px)");
function measure() {
  const [wide, high] = [innerWidth, innerHeight];
  get("wide").textContent = wide;
  get("high").textContent = high;
  const ratio = wide / high;
  const kind = ratio > 1.25 ? "wide" : ratio < .8 ? "tall" : "nearly square";
  const share = Math.round(100 * wide * high / (screen.width * screen.height));
  get("shape").textContent = `A ${kind} tile covering ${share}% of the screen.`;
  get("screen").style.aspectRatio = `${screen.width} / ${screen.height}`;
  get("footprint").style.width = `${Math.min(100, 100 * wide / screen.width)}%`;
  get("footprint").style.height = `${Math.min(100, 100 * high / screen.height)}%`;
  get("layout").textContent = narrow.matches
    ? "Under 1,100 pixels wide, the sections sit in a row along the top."
    : "At 1,100 pixels or wider, the sections sit in a column on the left.";
}
let queued = false;
addEventListener("resize", () => {
  if (queued) return;
  queued = true;
  requestAnimationFrame(() => { queued = false; measure(); });
});
measure();

// Access. Every check really tries the thing and reports what happened.
const limit = (promise, ms = 2500) =>
  Promise.race([promise, new Promise((_, no) => setTimeout(() => no(new Error("no answer")), ms))]);
const checks = [
  // The one thing it should reach. It also shows that a blocked line is not a broken test.
  ["This app's own files", "Read its own style sheet",
    () => limit(fetch("app.css")).then(reply => reply.ok || Promise.reject()), true],
  ["Internet", "Load a page from example.com",
    () => limit(fetch("https://example.com/", {mode: "no-cors"}))],
  ["Files on this computer", "Read /etc/hostname",
    () => limit(fetch("file:///etc/hostname"))],
  ["Other apps", "Read another app's files",
    () => limit(fetch("app://settings/index.html"))],
  ["Camera and microphone", "Ask for a video stream",
    () => navigator.mediaDevices?.getUserMedia
      ? limit(navigator.mediaDevices.getUserMedia({video: true, audio: true}))
      : Promise.reject(new Error("not offered"))],
  ["Location", "Ask where this computer is",
    () => limit(new Promise((yes, no) => navigator.geolocation.getCurrentPosition(yes, no)))],
  ["Clipboard", "Read what you last copied",
    () => navigator.clipboard?.readText
      ? limit(navigator.clipboard.readText())
      : Promise.reject(new Error("not offered"))],
];
let run = 0;
async function test() {
  const current = ++run;
  const list = get("checks");
  list.replaceChildren();
  for (const [name, attempt, action, expected = false] of checks) {
    const item = document.createElement("li");
    const [title, detail, result] = ["b", "small", "output"].map(tag => item.appendChild(document.createElement(tag)));
    title.textContent = name;
    detail.textContent = attempt;
    result.textContent = "Trying";
    list.append(item);
    let open = false;
    try { await action(); open = true; } catch {}
    if (current !== run) return;
    result.textContent = open ? "Allowed" : "Blocked";
    result.dataset.state = open === expected ? (open ? "own" : "blocked") : "wrong";
  }
}
get("again").addEventListener("click", test);

// Apps. This app ships with the desktop, so it may turn other apps' access off.
// It cannot allow anything: only the desktop's own question does that.
const answers = {
  allowed: ["Allowed", "Turn off", "denied"],
  denied: ["Off", "Ask next time", "ask"],
  ask: ["Will ask"],
};
// The line the person last changed, so the keyboard can stay on it.
let changed = "";
function listApps(apps) {
  const list = get("apps");
  const rows = apps.flatMap(({ app, name, access: asked }) => asked.length
    ? asked.map(entry => ({ app, name, ...entry }))
    : [{ name, words: "asks for nothing" }]);
  list.replaceChildren(...rows.map(({ app, name, kind, words, state }) => {
    const item = document.createElement("li");
    const [title, detail, result] = ["b", "small", "output"].map(tag => item.appendChild(document.createElement(tag)));
    title.textContent = name;
    detail.textContent = words[0].toUpperCase() + words.slice(1);
    if (!state) return item;
    item.dataset.entry = `${app} ${kind}`;
    item.tabIndex = -1;
    const [label, action, next] = answers[state];
    result.textContent = label;
    result.dataset.state = state;
    if (action) {
      const button = item.appendChild(document.createElement("button"));
      button.type = "button";
      button.textContent = action;
      button.setAttribute("aria-label", `${action}: ${name}, ${words}`);
      button.addEventListener("click", () => { changed = item.dataset.entry; access.set(app, kind, next); });
    }
    return item;
  }));
  // Keep the keyboard on the line that was just changed.
  const line = [...list.children].find(item => changed && item.dataset.entry === changed);
  (line?.querySelector("button") ?? line)?.focus();
  changed = "";
}
// The desktop sends the list again whenever any app's answer changes.
watch("access.list", listApps, error => { get("apps").textContent = error.message; });

// About. Only what any web page may know.
const engine = navigator.userAgent.match(/AppleWebKit\/([\d.]+)/);
const facts = {
  "Web engine": engine ? `WebKit ${engine[1]}` : "Unknown",
  "Display": `${screen.width} × ${screen.height}`,
  "Pixel ratio": String(devicePixelRatio),
  "Colour scheme": matchMedia("(prefers-color-scheme: dark)").matches ? "Dark" : "Light",
  "Motion": matchMedia("(prefers-reduced-motion: reduce)").matches ? "Reduced" : "Full",
  "Language": navigator.language,
  "Time zone": Intl.DateTimeFormat().resolvedOptions().timeZone,
  "Processor threads": String(navigator.hardwareConcurrency),
};
for (const [name, value] of Object.entries(facts)) {
  get("facts").append(
    Object.assign(document.createElement("dt"), {textContent: name}),
    Object.assign(document.createElement("dd"), {textContent: value}));
}
