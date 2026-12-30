import { access, apps, notifications, watch } from "/desktop.js";
import { ask, note } from "/kit.js";

const find = selector => document.querySelector(selector);
const clone = selector => find(selector).content.firstElementChild.cloneNode(true);
const strip = find("header clbr-tabs"), inbox = strip.firstElementChild;
const panel = find("#sidebar"), slot = find("#slot"), footer = find("footer");
const restart = footer.querySelector("button");
const main = find("main"), cover = find("#cover"), program = find("#program");
const picker = find("#picker"), menu = find("#tabmenu");
const post = message => window.webkit?.messageHandlers?.sidebar?.postMessage(JSON.stringify(message));
// The program whose window the desktop has put under the tabs, and what
// the sidebar last said about one it could not show.
let active = inbox, docked = "", said = "", waiting = 0, veiled = false;
// The sheet that closes over a program's window: the side it hangs from
// and whether it is down. It stays down while the desktop has the window
// away, while its word is waited for, and while another tab is gone to.
let hangs = "top", down = true, away = false, hold = 0, bound = null, leaving = 0;
let rising = 0, wiping = 0, veiling = 0, settle = 80;
const still = matchMedia("(prefers-reduced-motion: reduce)");

function badge(button, count) {
  if (!button) return;
  const name = button.querySelector("span").textContent;
  if (count > 0) button.dataset.badge = count > 99 ? "99+" : String(count);
  else delete button.dataset.badge;
  button.title = button.ariaLabel = count ? `${name} · ${count} unread` : name;
}

function layout(start = false, focus = false) {
  const box = slot.getBoundingClientRect();
  post({
    app: active.dataset.app ?? "", start, focus,
    top: Math.ceil(box.top), bottom: Math.ceil(innerHeight - box.bottom), inset: Math.ceil(box.left),
    right: Math.ceil(innerWidth - box.right)
  });
  gap();
}

const mine = () => active.hasAttribute("data-program");
const there = () => mine() && docked === active.dataset.app;

// How long one of the look's own times is, in milliseconds.
function span(name) {
  if (still.matches) return 0;
  const text = getComputedStyle(main).getPropertyValue(name).trim(), time = parseFloat(text);
  return Number.isFinite(time) ? time * (text.endsWith("ms") ? 1 : 1000) : 200;
}

// Draws the sheet as it stands: the cut in the fill where the window
// shows, and the part of the sheet's own writing that is seen.
function pose(moving = Boolean(wiping)) {
  const frame = main.getBoundingClientRect(), box = slot.getBoundingClientRect();
  const left = box.left - frame.left - main.clientLeft, top = box.top - frame.top - main.clientTop;
  const cut = { left, top, right: left + box.width, bottom: top + box.height };
  const clip = { top: 0, right: 0, bottom: 0, left: 0 };
  if (hangs === "right") {
    if (down) cut.right = cut.left;
    else clip.left = box.width;
  } else if (hangs === "left") {
    if (down) cut.left = cut.right;
    else clip.right = box.width;
  } else if (down) cut.top = cut.bottom;
  else clip.bottom = box.height;
  for (const [side, at] of Object.entries(cut)) main.style.setProperty(`--cut-${side}`, `${at}px`);
  for (const [side, by] of Object.entries(clip)) main.style.setProperty(`--clip-${side}`, `${by}px`);
  main.toggleAttribute("data-docked", mine() && (!down || moving));
}

// Moves the sheet down or up, hung from a side, in one of the look's times.
function slide(from, lower, time) {
  clearTimeout(wiping);
  wiping = 0;
  main.removeAttribute("data-wipe");
  // The same sheet hung from another side looks no different.
  hangs = from;
  pose(true);
  void main.offsetWidth;
  const long = span(time);
  down = lower;
  if (long) {
    main.style.setProperty("--wipe", `${long}ms`);
    main.setAttribute("data-wipe", "");
    wiping = setTimeout(() => {
      wiping = 0;
      main.removeAttribute("data-wipe");
      pose();
    }, long + 20);
  }
  pose(Boolean(long));
}

// Waits a while for the desktop's word on a window before saying it is not open.
function wait(long) {
  clearTimeout(hold);
  hold = setTimeout(() => {
    hold = 0;
    gap();
  }, long);
}

// Raises the sheet once the window lies under it, lowers it at once when
// the window goes, and says so in its place while there is no window.
function gap() {
  const own = mine(), here = there();
  const open = () => there() && !away && !hold && !veiled && !leaving;
  cover.hidden = !own;
  if (!open()) {
    clearTimeout(rising);
    rising = 0;
    if (!down) {
      clearTimeout(wiping);
      wiping = 0;
      main.removeAttribute("data-wipe");
      down = true;
      hangs = "top";
    }
  } else if (down && !rising) {
    // The window gets a moment to be drawn in its place first.
    rising = setTimeout(() => {
      rising = 0;
      if (open() && down) slide(hangs, false, "--calm");
    }, settle);
    settle = 80;
  }
  pose();
  if (!own) return;
  // On the way to another tab the sheet shows where it is going.
  const tab = bound ?? active;
  const name = tab.title, picture = tab.hasAttribute("data-program") ? tab.querySelector("img") : null;
  cover.toggleAttribute("data-quiet", here || away || veiled || Boolean(hold || leaving));
  program.querySelector("img").hidden = !picture;
  if (picture) program.querySelector("img").src = picture.src;
  program.querySelector("h2").textContent = name;
  program.querySelector("p").textContent = said || "Not open.";
  program.querySelector("button").textContent = `Open ${name}`;
  program.querySelector("button").disabled = said === "Opening…";
}

// Starts the program of a tab that shows no window. The desktop puts the
// window under the tabs when it comes.
async function open(tab) {
  const id = tab.dataset.app, name = tab.title;
  const say = text => {
    said = text;
    if (active === tab) gap();
  };
  clearTimeout(waiting);
  say("Opening…");
  try {
    await apps.open(id);
    waiting = setTimeout(() => say(`${name} has shown no window yet.`), 20000);
  } catch (error) {
    say(error.name === "NotAllowedError"
      ? "Right drawer may not open programs. Review its access in System."
      : error.message || `Couldn’t open ${name}.`);
  }
}

// Shows which tab is pressed, before what it holds is there.
function mark(button) {
  for (const tab of strip.children) tab.setAttribute("aria-pressed", String(tab === button));
  strip.style.setProperty("--index", [...strip.children].indexOf(button));
}

function select(button) {
  active = button;
  said = "";
  clearTimeout(waiting);
  clearTimeout(hold);
  hold = 0;
  mark(button);
  find("#notifications").hidden = button !== inbox;
  panel.hidden = button === inbox;
  panel.ariaLabel = button.title;
  panel.toggleAttribute("data-program", button.hasAttribute("data-program"));
  footer.hidden = !button.hasAttribute("data-terminal");
  layout(false, true);
}

function compact() {
  strip.toggleAttribute("compact", strip.clientWidth < strip.childElementCount * 152);
}

// A press on a program's tab opens it, once the desktop has had a moment
// to say that its window is there already. Until then the sheet shows the
// program's picture alone.
function arrive(tab) {
  select(tab);
  if (!tab.hasAttribute("data-program")) return;
  if (!there()) wait(600);
  waiting = setTimeout(() => {
    if (active === tab && docked !== tab.dataset.app) open(tab);
  }, 500);
  gap();
}

// Goes to a tab. A window that shows is covered first, by a sheet that
// comes from the side the tabs move to, and the next one is uncovered by
// a sheet that goes on the same way.
function go(tab) {
  const order = [...strip.children];
  const right = () => order.indexOf(tab) > order.indexOf(active);
  const land = () => {
    leaving = 0;
    bound = null;
    hangs = right() ? "left" : "right";
    arrive(tab);
  };
  if (leaving) {
    clearTimeout(leaving);
    if (tab === active) {
      // Back to the window that was being left.
      leaving = 0;
      bound = null;
      mark(tab);
      return gap();
    }
  } else if (tab === active || !there() || down) {
    if (tab !== active) hangs = right() ? "left" : "right";
    return arrive(tab);
  } else {
    slide(right() ? "right" : "left", true, "--quick");
  }
  bound = tab;
  mark(tab);
  leaving = setTimeout(land, span("--quick") + 40);
  gap();
}

strip.addEventListener("click", event => {
  const tab = event.target.closest("button");
  if (tab) go(tab);
});
program.querySelector("button").onclick = () => open(active);

// While the picker or the menu shows, the desktop puts the program's
// window away, so a press on them is not a press on the program.
// Runs once what was just drawn has had time to reach the screen. A fixed
// wait is not enough: a long list takes a while to draw the first time.
const drawn = then => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(then, 50)));

// The sheet goes down first, so the window is not seen to go.
const veil = on => {
  const shown = there() && !down, untold = veiling;
  veiling = 0;
  veiled = on;
  if (on && shown) {
    const turn = veiling = Symbol("veil");
    drawn(() => {
      if (veiling !== turn) return;
      veiling = 0;
      post({ veil: true });
    });
  } else if (on || !untold) {
    if (!on && mine()) wait(600);
    post({ veil: on });
  }
  gap();
};
find("#add").onclick = async () => {
  let all;
  try {
    all = await apps.list();
  } catch (error) {
    return note(error.name === "NotAllowedError"
      ? "Right drawer may not see your programs. Review its access in System."
      : "Couldn’t list your programs.");
  }
  const have = new Set([...strip.children].map(tab => tab.dataset.app));
  const rows = all.filter(each => (each.program || each.site || each.command) && !have.has(each.app))
    .sort((a, b) => a.name.localeCompare(b.name))
    .map(each => {
      const row = document.createElement("clbr-row"), mark = document.createElement("clbr-mark");
      row.setAttribute("label", each.name);
      row.value = each.app;
      mark.slot = "start";
      mark.of = each;
      row.append(mark);
      return row;
    });
  picker.querySelector("clbr-list").replaceChildren(...rows);
  picker.querySelector("p").textContent = rows.length
    ? "It shows under the tabs and keeps running when you switch away."
    : "Every program installed here is in the sidebar already.";
  veil(true);
  picker.showModal();
};
picker.addEventListener("close", () => veil(false));
picker.querySelector("clbr-list").addEventListener("act", event => {
  picker.close();
  post({ dock: event.detail.value });
});
// The other button on a program's tab shows its menu, as the button goes
// down, like the bar's. A press anywhere else puts the menu away.
const tabOf = event => event.button === 2 ? event.target.closest?.("button[data-program]") : null;
document.addEventListener("pointerdown", event => {
  if (menu.matches(":popover-open") && !menu.contains(event.target)) menu.hidePopover();
}, true);
strip.addEventListener("pointerdown", event => {
  const tab = tabOf(event);
  if (!tab) return;
  event.preventDefault();
  menu.dataset.app = tab.dataset.app;
  const box = tab.getBoundingClientRect();
  menu.style.top = `${box.bottom + 4}px`;
  menu.style.left = "0";
  menu.showPopover();
  menu.style.left = `${Math.max(8, Math.min(box.left, innerWidth - menu.offsetWidth - 8))}px`;
});
strip.addEventListener("contextmenu", event => event.preventDefault());
document.addEventListener("keydown", event => {
  if (event.key !== "Escape" || !menu.matches(":popover-open")) return;
  event.stopPropagation();
  menu.hidePopover();
}, true);
menu.addEventListener("toggle", event => veil(event.newState === "open"));
menu.querySelector("button").onclick = () => {
  menu.hidePopover();
  post({ undock: menu.dataset.app });
};

new ResizeObserver(compact).observe(strip);
new ResizeObserver(() => layout()).observe(slot);

window.setSidebarTabs = items => {
  const selected = active.dataset.app;
  const buttons = items.map(({ id, name, icon, terminal, program }) => {
    const button = inbox.cloneNode(true);
    delete button.dataset.badge;
    button.setAttribute("aria-controls", "sidebar");
    button.setAttribute("aria-pressed", "false");
    button.dataset.app = id;
    button.toggleAttribute("data-terminal", terminal);
    button.toggleAttribute("data-program", Boolean(program));
    button.title = button.ariaLabel = name;
    const glyph = button.querySelector("clbr-icon");
    if (icon.startsWith("data:image/")) {
      const image = new Image();
      image.alt = "";
      image.src = icon;
      glyph.replaceWith(image);
    } else {
      glyph.setAttribute("name", icon);
    }
    button.querySelector("span").textContent = name;
    return button;
  });
  strip.replaceChildren(inbox, ...buttons);
  strip.style.setProperty("--tabs", strip.childElementCount);
  compact();
  select(buttons.find(tab => tab.dataset.app === selected) ?? inbox);
};

// The desktop says which program's window lies under the tabs, or "".
window.setSidebarProgram = id => {
  docked = id;
  // Word of another tab's window leaves this tab's wait as it is.
  if (id && id === active.dataset.app) {
    said = "";
    clearTimeout(waiting);
    clearTimeout(hold);
    hold = 0;
  }
  gap();
};
// The desktop puts the window away for a while, as the sidebar's edge is
// dragged or the sidebar goes, and says when that is over. The window may
// have a new size then, and gets longer to draw it. The desktop is told
// once the sheet has been drawn, and moves the window only after that.
window.holdSidebarProgram = on => {
  away = on;
  if (!on) settle = 200;
  gap();
  if (on) drawn(() => post({ covered: true }));
};
// After a program was added: show its tab and open it.
window.pickSidebarTab = id => {
  const tab = [...strip.children].find(each => each.dataset.app === id);
  if (tab) tab.click();
};

window.terminalState = running => {
  footer.querySelector("[role=status]").textContent = running ? "Shell active" : "Session ended";
  footer.classList.toggle("running", running);
  restart.hidden = running;
};
restart.onclick = () => layout(true);
post({ ready: true });

const feed = find("#feed"), empty = find("#empty");
const recent = find("#recent"), unread = find("#unread");
const read = find("#read"), clear = find("#clear");
const clock = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" });
const day = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric" });
const expanded = new Set(), opened = new Set();
let history = [], onlyUnread = false;
const sender = item => JSON.stringify([item.app, item.name]);

function update(ids, action) {
  notifications.update(ids, action).catch(() => note("Couldn’t update notifications."));
}

function notice(item) {
  const { id, title, body, time, stays, read } = item;
  const row = clone("#notice");
  const stamp = row.querySelector("time"), sent = new Date(time);
  stamp.dateTime = sent.toISOString();
  stamp.title = sent.toLocaleString();
  stamp.textContent = (sent.toDateString() === new Date().toDateString() ? clock : day).format(sent);
  row.querySelector(".meta > clbr-icon").hidden = !stays;
  row.toggleAttribute("data-unread", !read);

  const toggle = row.querySelector(".toggle");
  toggle.title = toggle.ariaLabel = read ? "Mark as unread" : "Mark as read";
  toggle.querySelector("clbr-icon").setAttribute("name", read ? "mail" : "mail-open");
  toggle.onclick = () => update([id], read ? "unread" : "read");
  row.querySelector(".dismiss").onclick = () => update([id], "clear");

  const message = row.querySelector(".message");
  message.querySelector("strong").textContent = title;
  message.querySelector("span").textContent = body;
  message.setAttribute("aria-expanded", String(opened.has(id)));
  message.onclick = () => {
    if (!opened.delete(id)) opened.add(id);
    message.setAttribute("aria-expanded", String(opened.has(id)));
    // Keep the full message in view while reading in the filtered list.
    if (!read && !onlyUnread) update([id], "read");
  };
  for (const button of row.querySelectorAll("button")) button.dataset.key = id + button.className;
  return row;
}

function group(key, items) {
  const card = clone("#group"), more = card.querySelector(".sender button");
  const name = items[0].name || "An app";
  card.querySelector("clbr-mark").of = { name };
  card.querySelector(".sender strong").textContent = name;
  const open = expanded.has(key);
  more.hidden = items.length === 1;
  more.setAttribute("aria-expanded", String(open));
  more.dataset.key = key;
  more.querySelector("span").textContent = open ? "Less" : "+" + (items.length - 1);
  more.ariaLabel = (open ? "Collapse " : "Show all ") + name + " notifications";
  more.onclick = () => {
    if (open) expanded.delete(key);
    else expanded.add(key);
    render();
  };
  card.toggleAttribute("data-stacked", items.length > 1 && !open);
  for (const item of open ? items : items.slice(0, 1)) card.append(notice(item));
  return card;
}

function status(icon, title, text, retry = false) {
  empty.querySelector("clbr-icon").setAttribute("name", icon);
  empty.querySelector("h2").textContent = title;
  empty.querySelector("p").textContent = text;
  empty.querySelector("button").hidden = !retry;
  empty.hidden = false;
}

const visible = () => history.filter(item => !onlyUnread || !item.read);
const removable = () => visible().filter(item => !item.stays).map(item => item.id);

function render() {
  const count = history.filter(item => !item.read).length;
  find("#count").textContent = count;
  find("#count").hidden = !count;
  badge(inbox, count);
  read.disabled = !count;
  clear.disabled = !removable().length;
  clear.title = clear.ariaLabel = onlyUnread ? "Clear unread notifications" : "Clear recent notifications";
  recent.ariaPressed = String(!onlyUnread);
  unread.ariaPressed = String(onlyUnread);

  // The host sends newest first. Filter before stacking so a read top
  // card never conceals the newest unread message.
  const groups = new Map();
  for (const item of visible()) {
    const key = sender(item);
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key).push(item);
  }
  const focus = document.activeElement?.dataset.key;
  const top = feed.scrollTop;
  feed.replaceChildren(...Array.from(groups, ([key, items]) => group(key, items)));
  feed.hidden = !groups.size;
  empty.hidden = true;
  if (focus) {
    const next = [...feed.querySelectorAll("button")].find(button => button.dataset.key === focus && !button.hidden);
    (next ?? (onlyUnread ? unread : recent)).focus({ preventScroll: true });
  }
  feed.scrollTop = top;
  if (groups.size) return;
  if (onlyUnread) status("check-check", "You’re all caught up", "No unread notifications.");
  else status("bell", "No notifications yet", "New notifications will appear here.");
}

for (const filter of [recent, unread]) {
  filter.onclick = () => {
    onlyUnread = filter === unread;
    feed.scrollTop = 0;
    render();
  };
}
read.onclick = () => update(history.filter(item => !item.read).map(item => item.id), "read");
clear.onclick = async () => {
  const ids = removable();
  const title = "Clear " + ids.length + (onlyUnread ? " unread" : "") + (ids.length === 1 ? " notification?" : " notifications?");
  if (await ask({ title, act: "Clear", danger: true })) update(ids, "clear");
};

function stopped(error) {
  document.querySelector("dialog[open]")?.close();
  history = [];
  opened.clear();
  expanded.clear();
  render();
  find(".tools").hidden = true;
  if (error.name === "NotAllowedError") {
    status("bell-off", "Notification history is off", "Review Right drawer access in System, then try again.", true);
  } else status("bell-off", "History unavailable", "Couldn’t load notifications.", true);
}

async function start() {
  empty.hidden = true;
  try {
    const kind = "notifications.history";
    const state = await access.state(kind);
    if (state === "denied") return stopped({ name: "NotAllowedError" });
    if (state === "ask") status("bell", "Notification history", "Choose Allow on the desktop prompt to see recent and unread notifications.");
    watch(kind, items => {
      history = items;
      feed.style.removeProperty("visibility");
      for (const id of opened) if (!items.some(item => item.id === id)) opened.delete(id);
      for (const key of expanded) if (!items.some(item => sender(item) === key)) expanded.delete(key);
      find(".tools").hidden = false;
      render();
    }, stopped);
  } catch (error) { stopped(error); }
}
// The desktop pauses the watch while hidden. Wait for the new snapshot
// before showing cached messages, in case access changed while away.
document.addEventListener("visibilitychange", () => {
  if (document.hidden) feed.style.visibility = "hidden";
});
empty.querySelector("button").onclick = start;
start();
