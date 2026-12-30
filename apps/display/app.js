import "/kit.js";
import { displays, watch } from "/desktop.js";
import { around, beside, dropped, shape } from "./layout.js";

// The same page is the app's tile and the card under its item in the bar.
document.querySelector("main").innerHTML = `
  <div id="which" class="clbr-summary">
    <span class="clbr-symbol" aria-hidden="true"><clbr-icon name="monitor"></clbr-icon></span>
    <div><h2 id="title"></h2><p id="facts"></p></div>
  </div>
  <section id="layout" hidden>
    <div id="stage" role="group" aria-label="Monitors as they sit beside each other"></div>
    <small>Pick a monitor to set it. Drag it, or use the arrow keys, to move it beside another.</small>
  </section>
  <section>
    <p><label for="brightness"><clbr-icon name="sun"></clbr-icon> Brightness</label><output id="bright" for="brightness">–</output></p>
    <input id="brightness" type="range" min="0" max="100" step="1" disabled>
    <small id="fixed" hidden>This monitor does not take its brightness from the computer. Use its own buttons.</small>
  </section>
  <section>
    <p><label for="text"><clbr-icon name="type"></clbr-icon> Text size</label><output id="sized" for="text">–</output></p>
    <input id="text" type="range" min="80" max="150" step="5" disabled>
  </section>
  <section>
    <p><span id="scale-name"><clbr-icon name="scaling"></clbr-icon> Scale</span><output id="scaled"></output></p>
    <div id="scales" class="choice" role="group" aria-labelledby="scale-name"></div>
  </section>
  <section>
    <p><span id="rate-name"><clbr-icon name="activity"></clbr-icon> Refresh rate</span><output id="paced"></output></p>
    <div id="rates" class="choice" role="group" aria-labelledby="rate-name"></div>
  </section>
  <p id="trouble" role="alert" hidden></p>
  <footer id="trial" hidden>
    <p>Keep this?<small>It goes back in <b id="left"></b>.</small></p>
    <button id="back" class="plain">Go back</button><button id="keep" class="primary">Keep</button>
  </footer>`;

const get = id => document.getElementById(id);
const trouble = get("trouble");
// The desktop says why when it will not make a change, and so does this page.
const refused = error => { trouble.textContent = error.message; trouble.hidden = false; };
const ask = change => displays.set(change).then(() => { trouble.hidden = true; }, refused);
const tidy = number => String(Math.round(number * 100) / 100);

let [now, chosen, stopped] = [null, null, false];
const monitor = () => now?.monitors.find(each => each.name === chosen) ?? now?.monitors.find(each => each.main) ?? now?.monitors[0];

// A slider leads while it is being moved, by the pointer or by the arrow
// keys, so a value heard back a moment late does not pull it from under the hand.
function slider(input, figure, send) {
  let [latest, held, moving] = [null, false, 0];
  const place = () => {
    if (latest === null || held || moving) return;
    input.value = latest;
    figure.textContent = `${latest}%`;
  };
  input.addEventListener("pointerdown", () => { held = true; });
  for (const done of ["pointerup", "pointercancel", "blur"]) input.addEventListener(done, () => { held = false; place(); });
  input.addEventListener("input", () => {
    figure.textContent = `${input.value}%`;
    clearTimeout(moving);
    moving = setTimeout(() => { moving = 0; place(); }, 600);
    send(Number(input.value));
  });
  return percent => {
    input.disabled = percent === null;
    if (percent === null) return void (figure.textContent = "–");
    latest = percent;
    place();
  };
}
const brightness = slider(get("brightness"), get("bright"), percent => ask({ name: monitor().name, brightness: percent / 100 }));
const text = slider(get("text"), get("sized"), percent => ask({ text: percent / 100 }));

// A row of buttons where one is chosen. The buttons stay the same elements
// while what they offer does, so the chosen one can ease.
function choice(row, values, chosen, label, pick) {
  if (row.dataset.offers !== values.join()) {
    row.dataset.offers = values.join();
    row.style.setProperty("--across", values.length <= 5 ? values.length : Math.ceil(values.length / 2));
    row.replaceChildren(...values.map(value => {
      const button = document.createElement("button");
      button.textContent = label(value);
      button.addEventListener("click", () => pick(value));
      return button;
    }));
  }
  [...row.children].forEach((button, at) => { button.ariaPressed = String(values[at] === chosen); });
}

// The monitors drawn to scale, as they sit beside each other.
const stage = get("stage");
let dragging = false;
function arrange() {
  if (dragging) return;
  const boxes = now.monitors.map(shape);
  const all = around(boxes);
  const room = stage.getBoundingClientRect();
  const factor = Math.min(room.width / all.w, room.height / all.h);
  const [left, top] = [(room.width - all.w * factor) / 2, (room.height - all.h * factor) / 2];
  // The boxes are drawn anew. The one the keyboard was on keeps it.
  const focused = stage.contains(document.activeElement) ? document.activeElement.dataset.name : null;
  stage.replaceChildren(...boxes.map(box => {
    const others = boxes.filter(each => each !== box);
    const tile = document.createElement("button");
    tile.dataset.name = box.name;
    tile.textContent = now.monitors.find(each => each.name === box.name).title;
    tile.ariaPressed = String(box.name === monitor().name);
    tile.ariaLabel = `${tile.textContent}, at ${box.x} across and ${box.y} down`;
    const put = at => Object.assign(tile.style, {
      left: `${left + (at.x - all.x) * factor}px`, top: `${top + (at.y - all.y) * factor}px`,
      width: `${box.w * factor}px`, height: `${box.h * factor}px`,
    });
    put(box);
    const move = spot => spot && (spot.x !== box.x || spot.y !== box.y) && ask({ name: box.name, ...spot });
    tile.addEventListener("click", () => { chosen = box.name; draw(); });
    // An arrow key puts it on that side of the monitor it is nearest to.
    tile.addEventListener("keydown", event => {
      const side = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "above", ArrowDown: "below" }[event.key];
      if (!side || !others.length) return;
      event.preventDefault();
      const far = other => Math.hypot(other.x - box.x, other.y - box.y);
      move(beside(box, others.reduce((best, each) => far(each) < far(best) ? each : best), side));
    });
    tile.addEventListener("pointerdown", from => {
      if (from.button !== 0 || !others.length) return;
      tile.setPointerCapture(from.pointerId);
      let at = box;
      const follow = event => {
        dragging = true;
        at = { ...box, x: box.x + (event.clientX - from.clientX) / factor, y: box.y + (event.clientY - from.clientY) / factor };
        put(at);
      };
      const done = () => {
        tile.removeEventListener("pointermove", follow);
        if (!dragging) return;
        dragging = false;
        // It comes to rest against the nearest edge. The desktop's answer draws it there.
        if (!move(dropped(at, others))) arrange();
      };
      tile.addEventListener("pointermove", follow);
      tile.addEventListener("pointerup", done, { once: true });
      tile.addEventListener("pointercancel", done, { once: true });
    });
    return tile;
  }));
  if (focused) [...stage.children].find(tile => tile.dataset.name === focused)?.focus();
}

function draw() {
  const shown = monitor();
  // With nothing to set, nothing is offered: only what is wrong is said.
  for (const part of document.querySelectorAll("main > section, #trial")) part.hidden = !shown;
  get("title").textContent = shown ? shown.title : stopped ? "Display" : "No monitor";
  if (!shown) return void (get("facts").textContent = stopped ? "" : "The desktop could not read its monitors.");
  const sharp = shown.ppi ? ` · ${shown.ppi} ppi` : "";
  get("facts").textContent = `${shown.width} × ${shown.height} · ${tidy(shown.rate)} Hz${sharp}`;

  // With more than one, the drawing of them is also where one is picked.
  const several = now.monitors.length > 1;
  get("layout").hidden = !several;
  if (several) arrange();

  // Null is a monitor that has not answered yet, false one that never will.
  get("fixed").hidden = shown.brightness !== false;
  brightness(typeof shown.brightness === "number" ? Math.round(shown.brightness * 100) : null);
  text(now.text === null ? null : Math.round(now.text * 100));
  // Scaled, apps count fewer pixels than the monitor has. That is the room they get.
  get("scaled").textContent = shown.scale === 1 ? "" : `${Math.round(shown.width / shown.scale)} × ${Math.round(shown.height / shown.scale)}`;
  get("paced").textContent = `${tidy(shown.rate)} Hz`;
  choice(get("scales"), shown.scales, shown.scale, scale => `${tidy(scale)}×`, scale => ask({ name: shown.name, scale }));
  choice(get("rates"), shown.rates, shown.rate, tidy, rate => ask({ name: shown.name, rate }));

  get("trial").hidden = now.keep === null;
  if (now.keep !== null) get("left").textContent = now.keep === 1 ? "1 second" : `${now.keep} seconds`;
}

get("keep").addEventListener("click", () => displays.keep(true).catch(refused));
get("back").addEventListener("click", () => displays.keep(false).catch(refused));
addEventListener("resize", () => now && now.monitors.length > 1 && arrange());

function listen() {
  stopped = false;
  watch("displays", value => { trouble.hidden = true; now = value; draw(); }, error => {
    stopped = true;
    now = null;
    draw();
    refused(error);
  });
}
// The desktop keeps the card for a while after it closes. If the person has
// turned the access back on since, it works again the next time it opens.
document.addEventListener("visibilitychange", () => { if (stopped && !document.hidden) listen(); });
listen();
