// The launcher: the person's programs on a ring round the desktop's mark,
// and under it a search of every app and setting. It knows no app by name.
// The desktop says what is installed and what runs, and opens and closes
// what the person picks.
import { apps, closeWindow, programs, watch } from "/desktop.js";
import "/kit.js";
import { found, grouped } from "./find.js";
import { ringed, size, starts, turns } from "./ring.js";

const get = id => document.getElementById(id);
const [query, list, none, ring, caption, menu] = [get("query"), get("apps"), get("none"), get("ring"), get("caption"), get("menu")];
const make = (tag, set = {}) => Object.assign(document.createElement(tag), set);
const root = document.documentElement;
let installed = [];
let running = [];
let shown = [];
let rows = [];
let at = 0;

const runs = app => running.some(each => each.program === app.app);

// One row: the app's picture, its name, what it says it is for.
function row(app, labelled) {
  const row = make("li", { id: `app-${app.app}`, role: "option" });
  const enter = make("clbr-icon");
  enter.setAttribute("name", "corner-down-left");
  const name = make("span", { textContent: app.name });
  if (runs(app)) name.append(make("i", { title: "Running" }));
  row.append(
    make("clbr-mark", { of: app }),
    name,
    make("small", { textContent: app.about ?? "" }),
    make("em", { textContent: labelled && app.kind === "settings" ? "Settings" : "" }),
    enter,
  );
  row.addEventListener("click", () => open(app));
  // The pointer picks a row only when it moves, not when a list arrives under it.
  row.addEventListener("pointermove", () => pick(shown.indexOf(app)));
  return row;
}

// Marks the row Enter opens. The rows stay as they are, so a press is not lost.
function pick(index) {
  at = Math.max(0, Math.min(index, shown.length - 1));
  rows.forEach((row, index) => { row.ariaSelected = String(index === at); });
  query.setAttribute("aria-activedescendant", rows[at]?.id ?? "");
}

function draw() {
  const typed = query.value.trim();
  // With nothing typed everything shows, in groups. A search is one list, best first.
  const groups = typed ? [["", found(installed, typed)]] : grouped(installed);
  shown = groups.flatMap(([, inside]) => inside);
  rows = [];
  list.replaceChildren(...groups.flatMap(([name, inside]) => {
    const made = inside.map(app => row(app, !name));
    rows.push(...made);
    return name ? [make("li", { className: "group", role: "presentation", textContent: name }), ...made] : made;
  }));
  pick(at);
  none.hidden = shown.length > 0;
  if (installed.length) none.textContent = `Nothing here is for “${typed}”.`;
  more();
}

// Says whether rows are left below the last one that shows.
function more() {
  list.classList.toggle("more", list.scrollTop + list.clientHeight < list.scrollHeight - 2);
}
list.addEventListener("scroll", more, { passive: true });

async function open(app) {
  try {
    await apps.open(app.app);
    closeWindow();
  } catch (error) {
    list.replaceChildren();
    none.textContent = error.message;
    none.hidden = false;
  }
}

// The ring. A program keeps its button while it stays on the ring, so only
// its place and its light change, and nothing arrives twice.
const buttons = new Map();
// How far out the ring is and where the mark's middle is, in rem below the bar.
const [RING, MARK, LARGE] = [16.33, 5.265, 3.56];
function drawRing() {
  const on = ringed(installed, running);
  const where = turns(on.length);
  ring.style.setProperty("--size", `${size(on.length, RING, LARGE)}rem`);
  for (const [id, item] of buttons) if (!on.some(each => each.app.app === id)) { item.remove(); buttons.delete(id); }
  on.forEach(({ app, runs }, index) => {
    let item = buttons.get(app.app);
    if (!item) {
      item = make("li");
      const button = make("button", { type: "button" });
      button.append(make("clbr-mark", { of: app }));
      const say = () => { caption.textContent = app.name; caption.classList.add("said"); };
      const hush = () => caption.classList.remove("said");
      for (const [event, heard] of [["pointerenter", say], ["focus", say], ["pointerleave", hush], ["blur", hush]]) button.addEventListener(event, heard);
      button.addEventListener("click", () => open(app));
      // The other button of the mouse, and the keyboard's menu key, ask what can be done with it.
      button.addEventListener("pointerdown", event => {
        if (event.button !== 2) return;
        // The press stops here. Further up it would count as a press somewhere else, which shuts the menu.
        event.stopPropagation();
        offer(app, button);
      });
      button.addEventListener("keydown", event => {
        if (event.key !== "ContextMenu") return;
        event.preventDefault();
        offer(app, button);
      });
      item.append(button);
      buttons.set(app.app, item);
    }
    const turn = where[index] * Math.PI / 180;
    const [x, y] = [RING * Math.cos(turn), RING * Math.sin(turn)];
    const places = {
      "--x": `${x}rem`, "--y": `${y}rem`,
      // Closed, it waits behind the mark. On the way out, the ones at the bottom leave first.
      "--dx": `${-x * .82}rem`, "--dy": `${(MARK - y) * .82}rem`,
      "--ox": `${Math.cos(turn) * .4}rem`, "--oy": `${Math.sin(turn) * .4}rem`,
      "--wait": `${60 + Math.abs(index - (on.length - 1) / 2) * 26}ms`,
    };
    for (const [name, value] of Object.entries(places)) item.style.setProperty(name, value);
    item.firstChild.classList.toggle("runs", runs);
    item.firstChild.ariaLabel = runs ? `${app.name}, running` : app.name;
    if (ring.children[index] !== item) ring.insertBefore(item, ring.children[index] ?? null);
  });
  swell();
}

// The programs near the pointer swell, the one under it the most, and the others move along the ring to
// make room, as in a dock. The place under the pointer stays under it. When the ring is full the rest
// shrink a little, so the ends stay where they are, under the bar.
const [SWELL, REACH, SPAN] = [.62, 2.4, 170];
let pointer = null;
let swelling = 0;
function swell() {
  swelling = 0;
  const items = [...ring.children];
  const still = () => {
    ring.classList.remove("near");
    for (const item of items) for (const name of ["--mx", "--my", "--m"]) item.firstChild.style.removeProperty(name);
  };
  if (!pointer || items.length < 2 || "away" in root.dataset || matchMedia("(prefers-reduced-motion: reduce)").matches) return still();
  const rem = parseFloat(getComputedStyle(root).fontSize);
  const where = turns(items.length);
  const step = where[0] - where[1];
  // Where the ring's middle is, from where the first program rests on it.
  const [first, frame] = [items[0], items[0].offsetParent.getBoundingClientRect()];
  const turn = where[0] * Math.PI / 180;
  const middle = [
    frame.left + first.offsetLeft + first.offsetWidth / 2 - RING * rem * Math.cos(turn),
    frame.top + first.offsetTop + first.offsetHeight / 2 - RING * rem * Math.sin(turn),
  ];
  const [x, y] = [pointer[0] - middle[0], pointer[1] - middle[1]];
  // How much of it happens: all of it with the pointer on the ring, none a program and a half away from it.
  const off = Math.abs(Math.hypot(x, y) - RING * rem) / first.offsetWidth;
  const part = Math.min(1, Math.max(0, (1.9 - off) / 1.15));
  // The pointer's place along the ring, counted in programs from the first. Past either end it fades too.
  const under = (where[0] - Math.atan2(y, x) * 180 / Math.PI) / step;
  const past = Math.max(-under, under - (items.length - 1), 0);
  const much = y < -first.offsetHeight ? 0 : part * part * (3 - 2 * part) * Math.min(1, Math.max(0, 1.5 - past));
  if (!much) return still();
  const moved = items.map((_, index) => {
    const from = Math.max(-REACH, Math.min(REACH, index - under));
    const grown = Math.cos(Math.PI * from / (2 * REACH)) ** 2;
    const pushed = from / 2 + REACH / (2 * Math.PI) * Math.sin(Math.PI * from / REACH);
    return { at: index + SWELL * much * pushed, large: 1 + SWELL * much * grown };
  });
  // What does not fit on the ring is taken off every program alike.
  const fit = Math.min(1, SPAN / step / (moved.at(-1).at - moved[0].at));
  for (const each of moved) { each.at = under + (each.at - under) * fit; each.large *= fit; }
  // And neither end goes higher than the ring does.
  const [low, high] = [(where[0] - 90 - SPAN / 2) / step, (where[0] - 90 + SPAN / 2) / step];
  const slide = moved[0].at < low ? moved[0].at - low : Math.max(0, moved.at(-1).at - high);
  ring.classList.add("near");
  items.forEach((item, index) => {
    const to = (where[0] - (moved[index].at - slide) * step) * Math.PI / 180;
    const rest = where[index] * Math.PI / 180;
    const style = item.firstChild.style;
    style.setProperty("--mx", `${RING * rem * (Math.cos(to) - Math.cos(rest))}px`);
    style.setProperty("--my", `${RING * rem * (Math.sin(to) - Math.sin(rest))}px`);
    style.setProperty("--m", moved[index].large.toFixed(3));
  });
}
const follows = event => {
  pointer = event.type === "pointermove" ? [event.clientX, event.clientY] : null;
  swelling ||= requestAnimationFrame(swell);
};
document.addEventListener("pointermove", follows);
root.addEventListener("pointerleave", follows);

// The menu of one program on the ring: open it, and close it if it runs.
let offered = null;
function shut() {
  if (!offered) return;
  offered.ariaExpanded = "false";
  offered = null;
  menu.hidden = true;
  query.focus();
}
function offer(app, button) {
  shut();
  offered = button;
  button.ariaExpanded = "true";
  const entry = (label, act) => {
    const item = make("button", { type: "button", role: "menuitem", textContent: label });
    item.addEventListener("click", act);
    return item;
  };
  const trouble = make("p", { role: "alert", hidden: true });
  const quit = async () => {
    try {
      await Promise.all(starts(running, app.app).map(start => programs.quit(start)));
      shut();
    } catch (error) {
      // The menu stays, and says why nothing happened.
      trouble.textContent = error.message;
      trouble.hidden = false;
    }
  };
  menu.replaceChildren(make("h3", { textContent: app.name }), entry("Open", () => open(app)));
  if (runs(app)) menu.append(entry("Quit", quit));
  menu.append(trouble);
  // Under the program, and never off the side of the screen.
  const { left, width, bottom } = button.getBoundingClientRect();
  menu.hidden = false;
  const wide = menu.offsetWidth;
  menu.style.setProperty("--left", `${Math.max(8, Math.min(left + width / 2 - wide / 2, innerWidth - wide - 8))}px`);
  menu.style.setProperty("--top", `${bottom + 6}px`);
  // The keyboard goes to the menu, so the arrows and Enter pick from it.
  menu.querySelector("button").focus();
}
menu.addEventListener("keydown", event => {
  const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
  if (!step) return;
  const items = [...menu.querySelectorAll("button")];
  items[(items.indexOf(document.activeElement) + step + items.length) % items.length].focus();
  event.preventDefault();
});

// The only menu here is the launcher's own. The search field keeps the usual one for text.
document.addEventListener("contextmenu", event => { if (event.target !== query) event.preventDefault(); });

// A press anywhere else puts the menu away, and with no menu, the launcher.
get("mark").parentElement.addEventListener("pointerdown", event => {
  if (offered) {
    if (!event.target.closest("#menu")) shut();
    return;
  }
  if (!event.target.closest("#find, #ring button")) closeWindow();
});

query.addEventListener("input", () => { at = 0; draw(); list.scrollTop = 0; });
query.addEventListener("keydown", event => {
  const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
  if (event.key === "Enter" && shown[at]) open(shown[at]);
  else if (step && shown.length) {
    pick((at + step + shown.length) % shown.length);
    // The first row brings its group's name back into view with it.
    if (at === 0) list.scrollTop = 0;
    else rows[at].scrollIntoView({ block: "nearest" });
  } else return;
  event.preventDefault();
});

// Which programs run. A person who has not allowed that still has the ring, without its lights.
function follow() {
  watch("programs.running", now => { running = now; drawRing(); draw(); }, () => { running = []; drawRing(); draw(); });
}

// Each time the launcher shows it starts empty, with whatever is installed now.
// With nothing installed or removed since, nothing is drawn again while it opens.
let listed = "";
async function fresh() {
  query.focus();
  let now = [];
  let trouble = "";
  try {
    // A program opens as a tile. An app says how it opens, and one that does not is left out.
    now = (await apps.list()).filter(app => app.program || app.opens);
  } catch (error) {
    trouble = error.message;
  }
  const said = JSON.stringify([now, trouble]);
  if (said === listed) return;
  listed = said;
  installed = now;
  none.textContent = trouble || "No apps are installed.";
  drawRing();
  draw();
  list.scrollTop = 0;
}
// It opens and closes as the desktop says, by `data-away` on the page. The
// first time it is closed for a frame and then opens, so each part is seen
// to arrive that time too.
new MutationObserver(() => {
  if (!("away" in root.dataset)) return fresh();
  // Closing, the menu goes at once. What was typed stays until nothing of it shows.
  shut();
  pointer = null;
  swell();
  setTimeout(() => { if ("away" in root.dataset) { query.value = ""; at = 0; draw(); list.scrollTop = 0; } }, 200);
}).observe(root, { attributes: true, attributeFilter: ["data-away"] });
follow();
fresh();
requestAnimationFrame(() => requestAnimationFrame(() => { root.dataset.open = "true"; }));
