import { access, awake, bar, launcher, watch, workspaces } from "/desktop.js";

const get = id => document.getElementById(id);
// Text is set only when it differs, so a quiet second repaints nothing.
const say = (part, text) => { if (part.textContent !== text) part.textContent = text; };
// A part the person turned off is left out, without asking again at every start.
const allowed = async kind => await access.state(kind) !== "denied";

// The desktop's mark. A press shows the launcher, as its key does, and a
// second press hides it. Like a menu, it answers as the button goes down.
// Turned off, the mark stays and the desktop says why nothing opened.
get("home").addEventListener("pointerdown", event => {
  if (event.button === 0) launcher.show().catch(() => {});
});

// Workspaces that hold windows, and the one on screen. A button stays the
// same element while its workspace lasts, so its change of state can ease.
const [places, made] = [get("workspaces"), new Map()];
function place(id) {
  if (made.has(id)) return made.get(id);
  const [item, button] = [document.createElement("li"), document.createElement("button")];
  const number = document.createElement("span");
  button.className = "workspace";
  number.textContent = id;
  button.append(number, document.createElement("i"));
  button.addEventListener("click", () => workspaces.show(id));
  item.append(button);
  made.set(id, item);
  return item;
}
function drawPlaces(list) {
  const items = list.map(({ id, windows, showing }) => {
    const item = place(id);
    const count = Math.min(windows, 4);
    const marks = item.firstChild.lastChild;
    if (marks.childElementCount !== count)
      marks.replaceChildren(...Array.from({ length: count }, () => document.createElement("b")));
    item.firstChild.dataset.windows = windows;
    item.firstChild.ariaCurrent = String(showing);
    item.firstChild.ariaLabel = `Workspace ${id}, ${windows === 1 ? "1 window" : `${windows} windows`}`;
    return item;
  });
  for (const [id, item] of made) if (!items.includes(item)) { item.remove(); made.delete(id); }
  items.forEach((item, at) => { if (places.children[at] !== item) places.insertBefore(item, places.children[at] ?? null); });
}
if (await allowed("workspaces")) watch("workspaces", drawPlaces, () => drawPlaces([]));

// What other apps put in the bar. Each item is data the desktop hands over:
// an icon, a text and a section. No code of those apps runs here. A click
// asks the desktop for what the item leads to: the app's own page under the
// item, or the program the item stands for. A press of the other button
// asks for the item's menu, if it has one.
const [sections, drawn] = [{}, new Map()];
for (const section of document.querySelectorAll(".items")) sections[section.dataset.section] = section;
function centre(button) {
  const { left, width } = button.getBoundingClientRect();
  return Math.round(left + width / 2);
}
function item(key) {
  if (drawn.has(key)) return drawn.get(key);
  const [entry, button] = [document.createElement("li"), document.createElement("button")];
  button.append(document.createElement("img"), document.createElement("span"), document.createElement("clbr-icon"));
  button.firstChild.alt = "";
  // Like a menu, an item opens as the button goes down, not when it comes back up.
  button.addEventListener("pointerdown", event => {
    button.removeAttribute("title");
    // The marks are there or not: each is an empty text, which is not a yes.
    const [opens, menu] = ["opens" in button.dataset, "menu" in button.dataset];
    const at = centre(button);
    if (event.button === 0 && opens) bar.open(key, at).catch(() => {});
    if (event.button === 2 && menu) bar.menu(key, at).catch(() => {});
  });
  button.addEventListener("pointerleave", () => { button.title = button.dataset.title; });
  entry.append(button);
  drawn.set(key, entry);
  return entry;
}
// An app may have several items, one for each program running in the
// background, so an item is told by its key. A program whose own picture
// cannot be drawn gets the app's.
// The clock remains readable even when Calendar's bar item is turned off.
// Use that item for the existing date instead of adding a second icon.
const dateButton = get("date");
function openCalendar() {
  if (dateButton.disabled) return;
  dateButton.removeAttribute("title");
  bar.open("calendar", centre(dateButton)).catch(() => {});
}
dateButton.addEventListener("pointerdown", event => { if (event.button === 0) openCalendar(); });
dateButton.addEventListener("click", event => { if (!event.detail) openCalendar(); });
dateButton.addEventListener("pointerleave", () => { dateButton.title = dateButton.dataset.title; });
let unread = {};
function drawerBadge(counts) {
  unread = counts;
  const button = drawn.get("drawer")?.firstChild;
  if (!button) return;
  const { notifications = 0 } = counts;
  if (notifications) button.dataset.badge = notifications > 99 ? "99+" : String(notifications);
  else delete button.dataset.badge;
  const title = [button.dataset.name];
  if (notifications) title.push(`${notifications} unread notification${notifications === 1 ? "" : "s"}`);
  button.dataset.title = button.ariaLabel = title.join(" · ");
  if (!button.matches(":hover")) button.title = button.dataset.title;
}

function drawItems(items) {
  const calendar = items.find(item => item.key === "calendar");
  dateButton.disabled = !calendar?.opens;
  dateButton.dataset.title = calendar?.name ?? "";
  if (!dateButton.matches(":hover")) dateButton.title = dateButton.dataset.title;
  // Keep the drawer beyond the clock and outside the scrolling status list.
  items = items.filter(item => item !== calendar).map(item =>
    item.key === "drawer" ? { ...item, section: "end" } : item
  );
  for (const [key, entry] of drawn) if (!items.some(each => each.key === key)) { entry.remove(); drawn.delete(key); }
  for (const { key, name, section, icon, spare, text, opens, menu } of items) {
    const entry = item(key);
    const [button, [picture, words, symbol]] = [entry.firstChild, entry.firstChild.children];
    const named = icon?.startsWith("/icons/");
    symbol.hidden = !named;
    picture.hidden = !icon || named;
    picture.onerror = spare ? () => { picture.onerror = null; picture.src = spare; } : null;
    if (icon && picture.dataset.from !== icon) {
      picture.dataset.from = icon;
      if (named) symbol.style.setProperty("--icon", `url("${icon}")`);
      else picture.src = icon;
    }
    say(words, text);
    // The native tooltip would cover the popup as soon as it opens.
    button.dataset.title = name;
    if (!button.matches(":hover")) button.title = name;
    button.ariaLabel = text ? `${name}: ${text}` : name;
    if (key === "drawer") {
      button.dataset.name = name;
      drawerBadge(unread);
    }
    // What a press does is kept on the button, as it can change while the item stays.
    for (const [part, on] of [["opens", opens], ["menu", menu]]) {
      if (on) button.dataset[part] = ""; else delete button.dataset[part];
    }
    button.setAttribute("aria-haspopup", menu ? "menu" : "false");
    button.disabled = !opens && !menu;
    if (entry.parentElement !== sections[section]) sections[section].append(entry);
  }
  // Each section keeps the order the desktop gives, as items come and go.
  for (const [name, section] of Object.entries(sections)) {
    const wanted = items.filter(each => each.section === name).map(each => drawn.get(each.key));
    wanted.forEach((entry, at) => { if (section.children[at] !== entry) section.insertBefore(entry, section.children[at] ?? null); });
  }
}
if (await allowed("bar.items")) {
  watch("bar.items", drawItems, () => drawItems([]));
  watch("drawer.unread", drawerBadge, () => drawerBadge({}));
}

// The cup. Pressed, the computer does not lock, go dark or sleep by itself,
// until it is pressed again or the person logs out. It shows which holds,
// whoever changed it. Turned off, the cup is not there.
const cup = get("awake");
cup.firstChild.style.setProperty("--icon", 'url("/icons/coffee.svg")');
cup.addEventListener("pointerdown", event => {
  if (event.button === 0) awake.set({ on: cup.ariaPressed !== "true" }).catch(() => {});
});
if (await allowed("awake")) {
  watch("awake", ({ on }) => {
    cup.hidden = false;
    cup.ariaPressed = String(on);
    cup.title = on ? "Allow automatic sleep" : "Keep awake";
  }, () => { cup.hidden = true; });
}

// The clock changes on the minute, and wakes only then.
const day = new Intl.DateTimeFormat(undefined, { weekday: "short", day: "numeric", month: "short" });
const time = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit" });
function tick() {
  const now = new Date();
  const [date, hour] = [document.createElement("span"), document.createTextNode(time.format(now))];
  date.textContent = day.format(now);
  get("clock").replaceChildren(date, hour);
  get("clock").dateTime = now.toISOString();
  setTimeout(tick, 60_000 - (now.getSeconds() * 1000 + now.getMilliseconds()) + 20);
}
tick();
