// The things the person copied lately, newest first, to paste again. The
// desktop keeps them and says what they are. This page shows them, and
// tells the desktop which one to paste or to forget.
import { clips, closeWindow, watch } from "/desktop.js";
import "/kit.js";
import { ago, found, icon, label, numbered, stepped } from "./list.js";

const get = id => document.getElementById(id);
const [query, list, none] = [get("query"), get("clips"), get("none")];
const make = (tag, set = {}) => Object.assign(document.createElement(tag), set);
const root = document.documentElement;
let copied = [];
let shown = [];
let rows = [];
let at = 0;
// What the desktop said when it would not do something. It stays until the list is opened again.
let said = "";
// True once the keys that opened the list were pressed again while they were
// held: then letting go of them pastes the row that is marked.
let stepping = false;

function row(clip, index) {
  const row = make("li", { id: `clip-${clip.id}`, role: "option" });
  let first;
  if (clip.picture) first = make("img", { src: clip.picture, alt: "" });
  else {
    first = make("clbr-icon");
    first.setAttribute("name", icon(clip));
  }
  row.append(
    first,
    make("span", { textContent: label(clip) }),
    make("small", { textContent: ago(clip.time, Date.now()) }),
    make("b", { textContent: index < 9 ? String(index + 1) : "" }),
  );
  row.addEventListener("click", () => paste(clip));
  // The pointer picks a row only when it moves, not when a list arrives under it.
  row.addEventListener("pointermove", () => pick(index));
  return row;
}

// Marks the row Enter pastes.
function pick(index) {
  at = Math.max(0, Math.min(index, shown.length - 1));
  rows.forEach((row, index) => { row.ariaSelected = String(index === at); });
  query.setAttribute("aria-activedescendant", rows[at]?.id ?? "");
  rows[at]?.scrollIntoView({ block: "nearest" });
}

function draw() {
  shown = found(copied, query.value);
  rows = shown.map(row);
  list.replaceChildren(...rows);
  pick(at);
  none.hidden = shown.length > 0 && !said;
  if (!said) none.textContent = copied.length
    ? `Nothing you copied has “${query.value.trim()}” in it.`
    : "Nothing copied yet. What you copy shows here until you log out.";
  more();
}

// Says whether rows are left below the last one that shows.
function more() {
  list.classList.toggle("more", list.scrollTop + list.clientHeight < list.scrollHeight - 2);
}
list.addEventListener("scroll", more, { passive: true });

function trouble(error) {
  said = error.message;
  none.textContent = said;
  none.hidden = false;
}

// The desktop puts it back on the clipboard, closes this window and pastes
// into the window the person was in.
async function paste(clip) {
  stepping = false;
  try {
    await clips.paste(clip.id);
  } catch (error) {
    trouble(error);
  }
}

query.addEventListener("input", () => { at = 0; draw(); list.scrollTop = 0; });
query.addEventListener("keydown", event => {
  const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
  const row = event.ctrlKey ? numbered(event.key) : -1;
  if (event.key === "Enter" && shown[at]) paste(shown[at]);
  else if (step && shown.length) pick(stepped(at, step, shown.length));
  else if (row >= 0 && shown[row]) paste(shown[row]);
  else if (event.ctrlKey && event.key === "Backspace" && shown[at]) clips.forget(shown[at].id).catch(trouble);
  else return;
  event.preventDefault();
});

// The keys that opened the list, pressed again while it shows: the row
// before, as the person goes back through what they copied.
addEventListener("again", () => {
  if (!shown.length) return;
  stepping = true;
  pick(stepped(at, 1, shown.length));
});
// Letting go of the held key after that pastes. Shift may go first: it is not the one that counts.
addEventListener("keyup", event => {
  if (stepping && ["Meta", "Super", "OS", "Alt", "Control"].includes(event.key) && shown[at]) paste(shown[at]);
});

// A press beside the list closes it.
get("find").parentElement.addEventListener("pointerdown", event => {
  if (!event.target.closest("#find")) closeWindow();
});

// It opens and closes as the desktop says, by `data-away` on the page. Each
// time it opens it starts at the newest, with nothing typed.
function fresh() {
  said = "";
  stepping = false;
  query.value = "";
  at = 0;
  draw();
  list.scrollTop = 0;
  query.focus();
}
new MutationObserver(() => {
  if (!("away" in root.dataset)) fresh();
}).observe(root, { attributes: true, attributeFilter: ["data-away"] });

watch("clips", now => { copied = now; draw(); }, error => { copied = []; draw(); trouble(error); });
fresh();
requestAnimationFrame(() => requestAnimationFrame(() => { root.dataset.open = "true"; }));
