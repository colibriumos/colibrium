// Background: the pictures that can go behind everything, in a row the
// person turns through, and the one they pick put there. The desktop says
// which pictures there are and shows the one picked. This page names a
// picture only by the id the desktop gave it.
import { background, look, closeWindow } from "/desktop.js";

const get = id => document.getElementById(id);
const [row, name, note, said, tint] = [get("row"), get("name"), get("note"), get("said"), get("tint")];
const make = (tag, set = {}) => Object.assign(document.createElement(tag), set);
const root = document.documentElement;
const items = new Map();
let pictures = [];
let at = 0;
// The colours found in each picture so far, and the look as the desktop last gave it.
const found = new Map();
let worn = null;
let settling = 0;

// Puts each picture where it stands now: in the middle, one or two to a side, or out of sight beyond.
function place() {
  pictures.forEach((picture, index) => {
    const item = items.get(picture.id);
    const from = index - at;
    item.dataset.at = Math.abs(from) <= 2 ? String(from) : from < 0 ? "before" : "after";
    item.ariaSelected = String(from === 0);
  });
  const now = pictures[at];
  name.textContent = now?.name ?? "";
  name.parentElement.hidden = !now;
  get("previous").disabled = at === 0;
  get("next").disabled = at >= pictures.length - 1;
  note.textContent = !now ? "" : now.chosen ? "Behind your desktop now" : "Press Enter to put it behind your desktop";
  note.classList.remove("wrong");
  // The colours wait until the row has stopped turning, so a quick turn asks for none.
  clearTimeout(settling);
  settling = setTimeout(colours, 160);
}

// Shows the colours the accent can have: the theme's own, then the ones that stand out in the picture
// in the middle. Without leave to see the look there are none to show, and the desktop says so itself.
async function colours() {
  const picture = pictures[at];
  if (!worn || !picture) { tint.hidden = true; return; }
  if (!found.has(picture.id)) {
    try { found.set(picture.id, await background.colours(picture.id)); } catch { found.set(picture.id, []); }
    if (pictures[at] !== picture) return;
  }
  const button = (colour, label) => {
    const one = make("button", { type: "button", title: label, ariaLabel: label });
    one.ariaPressed = String(worn.accent === colour);
    one.addEventListener("click", event => wear(colour, event.detail > 0));
    return one;
  };
  // The theme's own accent is drawn from the theme's values, set round its swatch.
  const own = button(null, "The theme's own colour");
  const theme = worn.themes.find(each => each.chosen);
  for (const [value, given] of Object.entries(theme?.values ?? {})) own.style.setProperty(value, given);
  own.style.setProperty("--colour", "var(--accent)");
  const others = found.get(picture.id).map(colour => {
    const one = button(colour, `${colour}, from ${picture.name}`);
    one.style.setProperty("--colour", colour);
    return one;
  });
  tint.replaceChildren(make("span", { textContent: "Accent" }), own, ...(others.length ? [make("i"), ...others] : []));
  tint.hidden = false;
}

// Gives the desktop's accent a colour, or the theme's own back with null.
async function wear(accent, pointed) {
  try {
    await look.set({ accent });
    worn.accent = accent;
    for (const one of tint.querySelectorAll("button")) one.ariaPressed = "false";
    await colours();
    // After a press with the pointer the arrows go on turning the row. After one with the keys they stay here.
    if (pointed) row.focus(); else tint.querySelector('[aria-pressed="true"]')?.focus();
  } catch (error) {
    say(error);
  }
}

function draw() {
  for (const [id, item] of items) if (!pictures.some(each => each.id === id)) { item.remove(); items.delete(id); }
  pictures.forEach((picture, index) => {
    let item = items.get(picture.id);
    if (!item) {
      item = make("li", { role: "option", ariaLabel: picture.name });
      item.append(make("img", { src: picture.picture, alt: "", draggable: false, decoding: "async" }));
      // A press on the one in the middle picks it. A press on another turns the row to it.
      item.addEventListener("click", () => {
        const here = pictures.findIndex(each => each.id === picture.id);
        if (here === at) return choose();
        at = here;
        place();
      });
      items.set(picture.id, item);
    }
    if (row.children[index] !== item) row.insertBefore(item, row.children[index] ?? null);
  });
  place();
}

function turn(to) {
  const next = Math.min(pictures.length - 1, Math.max(0, to));
  if (next === at) return;
  at = next;
  place();
}

// Says what went wrong: under the name while there are pictures, so none is written over, and in the row's place when there are none.
function say(error) {
  if (pictures.length) {
    note.textContent = error.message;
    note.classList.add("wrong");
    return;
  }
  said.textContent = error.message;
  said.hidden = false;
}

// Puts the one in the middle behind everything and goes away, so the person sees it.
async function choose() {
  const picture = pictures[at];
  if (!picture) return;
  if (picture.chosen) return closeWindow();
  try {
    await background.set(picture.id);
    closeWindow();
  } catch (error) {
    say(error);
  }
}

// Asks the desktop afresh, and starts with the picture that shows now in the middle.
async function fresh() {
  try {
    pictures = await background.list();
    said.hidden = true;
  } catch (error) {
    pictures = [];
    say(error);
  }
  try { worn = pictures.length ? await look.list() : null; } catch { worn = null; }
  at = Math.max(0, pictures.findIndex(each => each.chosen));
  draw();
  row.focus();
}

get("previous").addEventListener("click", () => turn(at - 1));
get("next").addEventListener("click", () => turn(at + 1));
document.addEventListener("keydown", event => {
  if (event.target.closest(".clbr-pager")) return;
  // Among the colours the arrows go from one to the next, and Enter presses the one they are on.
  if (tint.contains(event.target)) {
    const all = [...tint.querySelectorAll("button")];
    const next = all[all.indexOf(event.target) + ({ ArrowLeft: -1, ArrowRight: 1 }[event.key] ?? 0)];
    if (next && next !== event.target) { event.preventDefault(); next.focus(); }
    return;
  }
  const to = { ArrowLeft: at - 1, ArrowRight: at + 1, Home: 0, End: pictures.length - 1 }[event.key];
  if (to !== undefined) { event.preventDefault(); return turn(to); }
  if (event.key === "Enter" || event.key === " ") { event.preventDefault(); choose(); }
});
// The wheel turns the row one picture at a time, however far it was spun.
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
