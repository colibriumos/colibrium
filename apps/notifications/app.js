import { notifications, watch } from "/desktop.js";

// How long a notification stays, and how many show at once. The rest wait their turn.
const [STAY, MOST] = [6000, 4];
const [list, shown] = [document.getElementById("notes"), new Map()];
const dismiss = id => notifications.dismiss(id).catch(() => {});

const clock = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit" });

function show({ id, name, title, body, time, stays }) {
  const item = document.getElementById("note").content.firstElementChild.cloneNode(true);
  const stamp = item.querySelector("time");
  const text = item.querySelector("p");
  item.querySelector("small").textContent = name;
  item.querySelector("strong").textContent = title;
  text.textContent = body;
  text.hidden = !body;
  const sent = new Date(time);
  if (Number.isFinite(sent.getTime())) {
    stamp.dateTime = sent.toISOString();
    stamp.textContent = clock.format(sent);
  } else stamp.hidden = true;
  item.toggleAttribute("data-stays", !!stays);

  // A single timeout runs only while the pointer is off the card.
  // A pinned notification stays until the desktop or the person dismisses it.
  let left = STAY, since, timer;
  const rest = () => {
    if (!timer) return;
    clearTimeout(timer);
    timer = undefined;
    left -= performance.now() - since;
  };
  const run = () => {
    if (timer || stays || !shown.has(id)) return;
    since = performance.now();
    timer = setTimeout(() => notifications.expire(id).catch(() => {}), left);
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

// Prepend the oldest waiting notes first so the newest is on top.
watch("notifications", notes => {
  const kept = new Set(notes.map(note => note.id));
  for (const id of [...shown.keys()]) if (!kept.has(id)) retire(id);
  for (const note of notes.toReversed()) if (!shown.has(note.id) && shown.size < MOST) show(note);
}, () => [...shown.keys()].forEach(retire));
