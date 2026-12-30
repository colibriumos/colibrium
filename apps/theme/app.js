// Theme: the looks the desktop can have, in a row the person turns
// through, and the one they pick put on everything. The desktop says which
// themes there are and what each changes. This page draws each one small
// from those values and names a theme only by the id the desktop gave it.
import { look, closeWindow } from "/desktop.js";

const get = id => document.getElementById(id);
const [row, name, about, note, said] = [get("row"), get("name"), get("about"), get("note"), get("said")];
const scene = get("scene");
const root = document.documentElement;
const items = new Map();
let themes = [];
let at = 0;

// Puts each theme where it stands now: in the middle, one or two to a side, or out of sight beyond.
function place() {
  themes.forEach((theme, index) => {
    const item = items.get(theme.id);
    const from = index - at;
    item.dataset.at = Math.abs(from) <= 2 ? String(from) : from < 0 ? "before" : "after";
    item.ariaSelected = String(from === 0);
  });
  const now = themes[at];
  name.textContent = now?.name ?? "";
  name.parentElement.hidden = !now;
  get("previous").disabled = at === 0;
  get("next").disabled = at >= themes.length - 1;
  about.textContent = now?.about ?? "";
  note.textContent = !now ? "" : now.chosen ? "Your theme now" : "Press Enter to use it";
  note.classList.remove("wrong");
}

// A theme's picture is the same small desktop each time, with that theme's values set round it.
function draw() {
  for (const [id, item] of items) if (!themes.some(each => each.id === id)) { item.remove(); items.delete(id); }
  themes.forEach((theme, index) => {
    let item = items.get(theme.id);
    if (!item) {
      item = Object.assign(document.createElement("li"), { role: "option", ariaLabel: theme.name });
      item.append(scene.content.cloneNode(true));
      // A press on the one in the middle picks it. A press on another turns the row to it.
      item.addEventListener("click", () => {
        const here = themes.findIndex(each => each.id === theme.id);
        if (here === at) return choose();
        at = here;
        place();
      });
      items.set(theme.id, item);
    }
    for (const [value, given] of Object.entries(theme.values)) item.style.setProperty(value, given);
    if (row.children[index] !== item) row.insertBefore(item, row.children[index] ?? null);
  });
  place();
}

function turn(to) {
  const next = Math.min(themes.length - 1, Math.max(0, to));
  if (next === at) return;
  at = next;
  place();
}

// Says what went wrong: under the name while there are themes, so none is written over, and in the row's place when there are none.
function say(error) {
  if (themes.length) {
    note.textContent = error.message;
    note.classList.add("wrong");
    return;
  }
  said.textContent = error.message;
  said.hidden = false;
}

// Puts the one in the middle on everything. The panel stays, since it changes with the rest.
// A theme comes with its own accent, so one picked before is let go.
async function choose() {
  const theme = themes[at];
  if (!theme || theme.chosen) return;
  try {
    await look.set({ theme: theme.id, accent: null });
    for (const each of themes) each.chosen = each === theme;
    place();
  } catch (error) {
    say(error);
  }
}

// Asks the desktop afresh, and starts with the person's theme in the middle.
async function fresh() {
  try {
    ({ themes } = await look.list());
    said.hidden = true;
  } catch (error) {
    themes = [];
    say(error);
  }
  at = Math.max(0, themes.findIndex(each => each.chosen));
  draw();
  row.focus();
}

get("previous").addEventListener("click", () => turn(at - 1));
get("next").addEventListener("click", () => turn(at + 1));
document.addEventListener("keydown", event => {
  if (event.target.closest(".clbr-pager")) return;
  const to = { ArrowLeft: at - 1, ArrowRight: at + 1, Home: 0, End: themes.length - 1 }[event.key];
  if (to !== undefined) { event.preventDefault(); return turn(to); }
  if (event.key === "Enter" || event.key === " ") { event.preventDefault(); choose(); }
});
// The wheel turns the row one theme at a time, however far it was spun.
let spun = 0;
document.addEventListener("wheel", event => {
  const now = performance.now();
  const by = Math.sign(Math.abs(event.deltaX) > Math.abs(event.deltaY) ? event.deltaX : event.deltaY);
  if (!by || now - spun < 140) return;
  spun = now;
  turn(at + by);
}, { passive: true });
// A press on nothing closes it.
row.parentElement.addEventListener("pointerdown", event => {
  if (event.target === row.parentElement || event.target === row) closeWindow();
});
document.addEventListener("contextmenu", event => event.preventDefault());

// It opens and closes as the desktop says, by `data-away` on the page.
new MutationObserver(() => { if (!("away" in root.dataset)) fresh(); })
  .observe(root, { attributes: true, attributeFilter: ["data-away"] });
fresh();
requestAnimationFrame(() => requestAnimationFrame(() => { root.dataset.open = "true"; }));
