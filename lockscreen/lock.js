// The screen that covers everything until the person gives their password.
// It draws and it asks. The program that shows it decides: the password is
// sent there once and kept nowhere here.
const get = id => document.getElementById(id);
const [door, field, password, said, who] = ["door", "field", "password", "said", "who"].map(get);
const [power, ways] = [get("power"), get("ways")];

async function call(name, body = "") {
  const reply = await fetch(`/call/${name}`, { method: "POST", body });
  return reply.json();
}

// The time changes on the minute, and wakes only then.
const hour = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit" });
const day = new Intl.DateTimeFormat(undefined, { weekday: "long", month: "long", day: "numeric" });
function tick() {
  const now = new Date();
  const parts = hour.formatToParts(now);
  const half = parts.find(part => part.type === "dayPeriod")?.value;
  const digits = parts.filter(part => part.type !== "dayPeriod").map(part => part.value).join("").trim();
  const small = document.createElement("small");
  small.textContent = half ?? "";
  get("hour").replaceChildren(digits, ...(half ? [small] : []));
  get("hour").dateTime = now.toISOString();
  get("day").textContent = day.format(now);
  setTimeout(tick, 60_000 - (now.getSeconds() * 1000 + now.getMilliseconds()) + 20);
}
tick();

// What the program told last: who can be let in, the keyboard, Wi-Fi, and
// how many wrong passwords the system allows.
let state = { kind: "lock", people: [], layout: null, wifi: null, rule: null };
let person = 0;
function draw() {
  const login = state.kind === "login";
  document.title = login ? "Log in" : "Locked";
  get("go").ariaLabel = login ? "Log in" : "Unlock";
  // Nothing of anyone's runs before a login, so nothing is lost by a restart.
  get("lost").hidden = login;
  person = Math.min(person, Math.max(state.people.length - 1, 0));
  who.textContent = state.people[person] ?? "";
  who.classList.toggle("several", state.people.length > 1);
  who.tabIndex = state.people.length > 1 ? 0 : -1;
  who.title = state.people.length > 1 ? "Someone else" : "";
  get("layout").hidden = !state.layout;
  get("layout").lastElementChild.textContent = state.layout ?? "";
  const wifi = state.wifi;
  get("wifi").hidden = !wifi;
  if (wifi) {
    const bars = !wifi.on ? "off" : !wifi.joined ? "0" : wifi.strength < 0.34 ? "1" : wifi.strength < 0.67 ? "2" : "3";
    get("wifi").dataset.bars = bars;
    get("wifi").ariaLabel = !wifi.on ? "Wi-Fi is off" : wifi.joined ? "Wi-Fi is on" : "Wi-Fi is on, with no network";
  }
}
addEventListener("state", event => { state = event.detail; draw(); });
// At a login with several people, the name is pressed for the next one.
who.addEventListener("click", () => {
  if (state.people.length < 2) return;
  person = (person + 1) % state.people.length;
  draw();
  say("");
  password.focus();
});

function say(text, warn = false) {
  said.textContent = text;
  said.classList.toggle("warn", warn);
}
function shake() {
  field.classList.remove("wrong");
  void field.offsetWidth;
  field.classList.add("wrong");
}
// What is said after a password that did not open the screen.
function refusal(answer) {
  if (!answer.wrong) return answer.said || "The password could not be checked.";
  const { tries, minutes } = state.rule ?? {};
  const rule = tries && minutes
    ? `${tries} wrong passwords in a row lock this account for ${minutes} ${minutes === 1 ? "minute" : "minutes"}.`
    : "";
  return ["That password was not right.", answer.said, answer.said ? "" : rule].filter(Boolean).join(" ");
}

let checking = false;
door.addEventListener("submit", async event => {
  event.preventDefault();
  const typed = password.value;
  const name = state.people[person];
  if (!typed || !name || checking) return;
  checking = true;
  password.value = "";
  password.readOnly = true;
  door.classList.add("checking");
  say("");
  let answer;
  try {
    answer = await call(`try/${encodeURIComponent(name)}`, typed);
  } catch {
    answer = { ok: false, wrong: false, said: "" };
  }
  checking = false;
  door.classList.remove("checking");
  if (answer.ok) {
    document.body.classList.add("open");
    return;
  }
  password.readOnly = false;
  say(refusal(answer), true);
  shake();
  password.focus();
});

// Whatever is typed goes to the field. Escape empties it, or closes the menu.
const caps = "Caps Lock is on.";
addEventListener("keydown", event => {
  if (event.key === "Escape") {
    if (!ways.hidden) return shut();
    password.value = "";
    return;
  }
  const held = event.getModifierState?.("CapsLock");
  if (held && !said.textContent) say(caps);
  if (!held && said.textContent === caps) say("");
  // Tab still goes round the buttons, and Enter or Space presses the one
  // it is on. A letter typed anywhere, or any key with nothing chosen,
  // goes to the field.
  const on = document.activeElement;
  const button = on instanceof HTMLButtonElement;
  const letter = event.key.length === 1 && !(button && event.key === " ");
  if (on !== password && (letter || !button)) password.focus();
}, true);

// The power button opens two choices. Nothing happens at one press.
function shut() {
  ways.hidden = true;
  power.ariaExpanded = "false";
  password.focus();
}
power.addEventListener("click", () => {
  if (!ways.hidden) return shut();
  ways.hidden = false;
  power.ariaExpanded = "true";
  ways.querySelector("button").focus();
});
ways.addEventListener("click", async event => {
  const does = event.target.closest("button")?.dataset.does;
  if (!does) return;
  shut();
  const answer = await call("power", does).catch(() => ({ ok: false, said: "" }));
  if (!answer.ok) say(answer.said || "The computer did not answer.", true);
});
addEventListener("pointerdown", event => {
  if (!ways.hidden && !ways.contains(event.target) && !power.contains(event.target)) shut();
});
// A press on the picture leaves the keyboard with the field.
addEventListener("pointerup", event => {
  if (ways.hidden && !event.target.closest("button")) password.focus();
});
ways.addEventListener("keydown", event => {
  if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
  const buttons = [...ways.querySelectorAll("button")];
  const next = buttons.indexOf(document.activeElement) + (event.key === "ArrowDown" ? 1 : -1);
  buttons[(next + buttons.length) % buttons.length].focus();
  event.preventDefault();
});

state = await call("state");
draw();
password.focus();
// The program is told the page has drawn. If it never hears this, it shows
// a plain field of its own, so a fault here cannot lock anyone out.
requestAnimationFrame(() => call("drawn").catch(() => {}));
