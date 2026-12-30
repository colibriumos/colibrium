import "/kit.js";
import { sound, watch } from "/desktop.js";
import { percent } from "./sound.js";

const get = id => document.getElementById(id);
const [where, volume, figure, muted, trouble] = ["where", "volume", "figure", "muted", "trouble"].map(get);

// A fixed envelope makes the scale easy to recognise at any volume.
// Only input and changes from the desktop move it.
const bars = Array.from({ length: 48 }, (_, index) => {
  const bar = document.createElement("i");
  const x = index / 47;
  const wave = Math.sin(11 * x) * Math.cos(7 * x);
  bar.style.height = `${18 + 65 * Math.abs(wave) + 10 * Math.sin(83 * x)}%`;
  return bar;
});
get("wave").append(...bars);
function read(value) {
  const amount = Math.round(bars.length * value / 100);
  bars.forEach((bar, at) => bar.classList.toggle("lit", at < amount));
  figure.textContent = value === null ? "–" : `${value}%`;
  get("speaker").setAttribute("name", muted.checked || !value ? "volume-x" : value < 50 ? "volume-1" : "volume-2");
}

// The desktop says why when it will not make a change, and so does this card.
function refused(error) {
  trouble.textContent = error.message;
  trouble.hidden = false;
  // The switch goes back to what is true. The slider follows in a moment.
  if (latest) { muted.checked = latest.muted; place(); }
}
const ask = change => sound.set(change).then(() => { trouble.hidden = true; }, refused);

// While the slider is being moved it leads, by the pointer or by the arrow
// keys, so a level heard back a moment late does not pull it from under the hand.
let [latest, held, moving, stopped] = [null, false, 0, false];
function place() {
  if (!latest || held || moving) return;
  volume.value = percent(latest.volume);
  read(volume.valueAsNumber);
}
volume.addEventListener("pointerdown", () => { held = true; });
for (const done of ["pointerup", "pointercancel", "blur"]) volume.addEventListener(done, () => { held = false; place(); });
volume.addEventListener("input", () => {
  read(volume.valueAsNumber);
  clearTimeout(moving);
  moving = setTimeout(() => { moving = 0; place(); }, 400);
  ask({ volume: volume.value / 100 });
});
muted.addEventListener("change", () => ask({ muted: muted.checked }));

function listen() {
  stopped = false;
  watch("sound", now => {
    trouble.hidden = true;
    latest = now;
    volume.disabled = muted.disabled = !now;
    where.textContent = now ? now.output ?? "Default output" : "No sound output";
    if (!now) { muted.checked = false; volume.value = 0; return read(null); }
    muted.checked = now.muted;
    place();
  }, error => {
    stopped = true;
    volume.disabled = muted.disabled = true;
    latest = null;
    where.textContent = "Output unavailable";
    muted.checked = false;
    volume.value = 0;
    read(null);
    refused(error);
  });
}
// The desktop keeps this card for a while after it closes. If the person
// has turned the access back on since, it works again the next time it opens.
document.addEventListener("visibilitychange", () => { if (stopped && !document.hidden) listen(); });
listen();
