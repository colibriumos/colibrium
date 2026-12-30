import { day, distance, page, shift, week } from "./dates.js";

const get = id => document.getElementById(id);
const grid = get("grid");
const format = options => new Intl.DateTimeFormat(undefined, { calendar: "gregory", ...options }).format;
const month = format({ month: "long" });
const shortMonth = format({ month: "short" });
const weekday = format({ weekday: "short" });
const fullDate = format({ dateStyle: "full" });
const caption = format({ weekday: "long", month: "short", day: "numeric" });
const relative = new Intl.RelativeTimeFormat(undefined, { numeric: "auto" });
const locale = new Intl.Locale(new Intl.DateTimeFormat().resolvedOptions().locale);
const info = locale.getWeekInfo?.() ?? locale.weekInfo;
const first = (info?.firstDay ?? 1) % 7;
const weekend = info?.weekend ?? [6, 7];

let today, selected, preferred, months, midnight;
const dayOfWeek = date => (date.getDay() - first + 7) % 7;
const isWeekend = date => weekend.includes(date.getDay() || 7);

for (const date of page(new Date(), first).slice(0, 7)) {
  const label = document.createElement("span");
  label.textContent = weekday(date);
  label.toggleAttribute("data-weekend", isWeekend(date));
  get("weekdays").append(label);
}

function draw(focus = false, direction = 0) {
  get("month").hidden = months;
  get("month").textContent = month(selected);
  get("year").textContent = selected.getFullYear();
  get("period").ariaExpanded = String(months);
  get("previous").ariaLabel = months ? "Previous year" : "Previous month";
  get("next").ariaLabel = months ? "Next year" : "Next month";
  get("dates").ariaLabel = months ? "Months" : "Days";
  get("dates").classList.toggle("months", months);
  get("weekdays").hidden = months;

  const dates = months
    ? Array.from({ length: 12 }, (_, i) => shift(selected, i - selected.getMonth(), preferred))
    : page(selected, first);
  const matches = (a, b) => months
    ? a.getMonth() === b.getMonth() && a.getFullYear() === b.getFullYear()
    : +a === +b;
  const buttons = dates.map(date => {
    const button = document.createElement("button");
    button.textContent = months ? shortMonth(date) : date.getDate();
    button.ariaLabel = months ? month(date) : fullDate(date);
    button.ariaPressed = String(matches(date, selected));
    button.tabIndex = matches(date, selected) ? 0 : -1;
    if (matches(date, today)) button.ariaCurrent = "date";
    button.toggleAttribute("data-outside", !months && date.getMonth() !== selected.getMonth());
    button.onclick = () => select(date, true);
    return button;
  });
  grid.replaceChildren(...buttons);
  if (focus) grid.querySelector('[tabindex="0"]').focus({ preventScroll: true });
  if (direction) {
    grid.dataset.turn = direction > 0 ? "forward" : "back";
    // A second turn can start before the first finishes.
    for (const motion of grid.getAnimations()) motion.currentTime = 0;
  }

  const days = distance(today, selected);
  get("selected").textContent = caption(selected);
  get("detail").textContent = "Week " + week(selected) + (days ? " · " + relative.format(days, "day") : "");
  get("today").disabled = !months && !days;
}

grid.addEventListener("animationend", () => delete grid.dataset.turn);

function select(date, focus) {
  const turn = months ? 0 : (date.getFullYear() - selected.getFullYear()) * 12 + date.getMonth() - selected.getMonth();
  selected = date;
  preferred = date.getDate();
  months = false;
  draw(focus, turn);
}

function turn(by, focus = false) {
  const before = selected;
  selected = shift(selected, by, preferred);
  draw(focus, months && selected.getFullYear() === before.getFullYear() ? 0 : by);
}

get("previous").onclick = () => turn(months ? -12 : -1);
get("next").onclick = () => turn(months ? 12 : 1);
get("today").onclick = () => select(today, true);
get("period").onclick = () => { months = !months; draw(true); };

document.addEventListener("keydown", event => {
  if (event.altKey || event.ctrlKey || event.metaKey) return;
  const stride = months ? 3 : 7;
  const offsets = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -stride, ArrowDown: stride };
  if (event.key === "PageUp" || event.key === "PageDown") {
    turn((event.key === "PageUp" ? -1 : 1) * (months || event.shiftKey ? 12 : 1), true);
  } else if (Object.hasOwn(offsets, event.key)) {
    const by = offsets[event.key];
    if (months) turn(by, true);
    else select(day(selected, by), true);
  } else if (event.key === "Home" || event.key === "End") {
    const end = event.key === "End";
    if (months) turn((end ? 11 : 0) - selected.getMonth(), true);
    else select(day(selected, (end ? 6 : 0) - dayOfWeek(selected)), true);
  } else if (event.key.toLowerCase() === "t") {
    select(today, true);
  } else return;
  event.preventDefault();
});

// The host caches a dismissed popup. Open on today each time and never
// run a timer while it is away. Leave an explicitly browsed date in place.
function refresh(opening) {
  clearTimeout(midnight);
  if ("away" in document.documentElement.dataset) {
    delete grid.dataset.turn;
    return;
  }
  const now = new Date();
  const follow = opening || (!months && +selected === +today);
  today = day(now);
  if (follow) {
    selected = today;
    preferred = today.getDate();
    months = false;
  }
  draw(!opening && grid.contains(document.activeElement));
  const next = new Date(now);
  next.setHours(24, 0, 0, 0);
  midnight = setTimeout(() => refresh(false), next - now);
}
new MutationObserver(() => refresh(true)).observe(document.documentElement, { attributeFilter: ["data-away"] });
refresh(true);
