// Shows the desktop's parts and lets you restyle them. The frame, the lists
// and the questions come from /kit.js. Its one call to the desktop sends a
// notification.
import { notify } from "/desktop.js";
import { ask, note } from "/kit.js";

const get = id => document.getElementById(id);
const root = document.documentElement;

// What the person has changed, written as the CSS an app would paste.
const own = new Map();
function restyle(name, value) {
  if (value) own.set(name, value); else own.delete(name);
  if (value) root.style.setProperty(name, value); else root.style.removeProperty(name);
  const lines = [...own].map(([name, value]) => `  ${name}: ${value};`);
  get("css").textContent = lines.length ? `:root {\n${lines.join("\n")}\n}` : "/* Nothing changed yet. */";
}

get("themes").addEventListener("change", ({ target }) => {
  if (target.value === "light") root.dataset.theme = "light"; else delete root.dataset.theme;
});
get("accents").addEventListener("change", ({ target }) => restyle("--accent", target.value));
get("round").addEventListener("input", ({ target }) => restyle("--round", `${target.value}px`));
get("blur").addEventListener("input", ({ target }) => {
  restyle("--glass-blur", `${target.value}px`);
  get("blur-size").textContent = `${target.value} px`;
});
get("blur-size").textContent = `${get("blur").value} px`;
restyle();

// Frames drawn each second while the scene moves behind the glass.
let frames = 0, since = 0;
function count(now) {
  if (!get("move").checked) return;
  frames++;
  if (now - since >= 1000) {
    get("rate").textContent = Math.round(frames * 1000 / (now - since));
    frames = 0;
    since = now;
  }
  requestAnimationFrame(count);
}
function move() {
  const moving = get("move").checked;
  get("scene").classList.toggle("moving", moving);
  get("rate").textContent = moving ? "…" : "Still";
  frames = 0;
  since = performance.now();
  if (moving) requestAnimationFrame(count);
}
get("move").addEventListener("change", move);
// A reloaded page can keep the switch where it was.
move();

// A list where one row is picked says which, each time that changes.
const picked = () => get("picked").textContent = `value is "${get("networks").value}". The list fires change when another is picked, by a press or the arrows.`;
get("networks").addEventListener("change", picked);
picked();

get("ask").addEventListener("click", async () => {
  const gone = await ask({
    title: "Delete 3 photos?",
    text: "This is the gallery, so nothing is deleted. A real app would say here what is lost.",
    act: "Delete", cancel: "Keep them", danger: true,
  });
  note(gone ? "You chose “Delete”" : "You chose “Keep them”");
});
get("join").addEventListener("click", async () => {
  const typed = await ask({ title: "Join Workshop", text: "Nothing is joined here.", field: { label: "Password", type: "password" }, act: "Join" });
  note(typed === null ? "You backed out" : `You typed ${typed.length} ${typed.length === 1 ? "character" : "characters"}`);
});
get("tell").addEventListener("click", () => note("Saved"));
// The desktop shows a notification in the corner of the screen. If the
// person has turned that off, the desktop says so itself.
let sent = 0;
get("notify").addEventListener("click", () => {
  notify("Export finished", `${++sent === 1 ? "1 photo" : `${sent} photos`} saved to Pictures.`).catch(() => {});
});

const engine = [
  ["Glass inside a window", CSS.supports("backdrop-filter", "blur(1px)") || CSS.supports("-webkit-backdrop-filter", "blur(1px)")],
  ["Layers, so an app's CSS always wins", "CSSLayerBlockRule" in window],
  ["Mixed colours", CSS.supports("color", "color-mix(in oklab, red, blue)")],
  ["Elements of the desktop's own", "customElements" in window && "attachShadow" in Element.prototype],
  ["A frame that follows its own width", CSS.supports("container-type", "inline-size")],
  ["Menus and notes without script", "popover" in HTMLElement.prototype],
  ["Menus placed by their button", CSS.supports("anchor-name", "--a")],
  ["Motion when something appears", "CSSStartingStyleRule" in window],
  ["Motion when something leaves", CSS.supports("transition-behavior", "allow-discrete") && CSS.supports("overlay", "auto")],
  ["Springy easing", CSS.supports("transition-timing-function", "linear(0, 1)")],
];
get("support").replaceChildren(...engine.map(([name, works]) =>
  Object.assign(document.createElement("clbr-row"), { label: name, state: works ? "Works" : "Missing", tone: works ? "good" : "bad" })));
