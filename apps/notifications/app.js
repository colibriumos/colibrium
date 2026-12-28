import { notifications, watch } from "/desktop.js";

// How long a notification stays, and how many show at once. The rest wait their turn.
const [STAY, MOST] = [6000, 4];
const [list, shown] = [document.getElementById("notes"), new Map()];
const dismiss = id => notifications.dismiss(id).catch(() => {});

function show({ id, name, title, body, stays }) {
  const item = document.getElementById("note").content.firstElementChild.cloneNode(true);
  const [from, head, text] = item.querySelector("article").children;
  [from.textContent, head.textContent, text.textContent] = [name, title, body];
  text.hidden = !body;
  // Its time stands still while the pointer rests on it. The line along
  // its bottom shows what is left, a step each second.
  let [left, since, timer, ticks] = [STAY, 0, 0, 0];
  const draw = () => item.style.setProperty("--left", Math.max(0, left - (performance.now() - since)) / STAY);
  const rest = () => { clearTimeout(timer); clearInterval(ticks); left -= performance.now() - since; };
  // One that stays is for something still going on: the desktop takes it
  // away when that is over, and a click still does.
  item.toggleAttribute("data-stays", !!stays);
  const run = () => {
    // The pointer may leave one that has already gone.
    if (!shown.has(id) || stays) return;
    since = performance.now();
    timer = setTimeout(dismiss, left, id);
    ticks = setInterval(draw, 1000);
  };
  item.addEventListener("pointerenter", rest);
  item.addEventListener("pointerleave", run);
  item.addEventListener("click", () => dismiss(id));
  list.prepend(item);
  shown.set(id, { item, rest });
  run();
}

function retire(id) {
  const { item, rest } = shown.get(id);
  shown.delete(id);
  rest();
  item.dataset.leaving = "";
  setTimeout(() => item.remove(), 400);
}

// The desktop keeps the notifications. This app only shows them, oldest
// first, and dismisses each when its time is up or it is clicked.
watch("notifications", notes => {
  const kept = new Set(notes.map(note => note.id));
  for (const id of [...shown.keys()]) if (!kept.has(id)) retire(id);
  for (const note of notes.toReversed()) if (!shown.has(note.id) && shown.size < MOST) show(note);
}, () => [...shown.keys()].forEach(retire));
