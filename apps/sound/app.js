import { access, bar, watch } from "/desktop.js";
import { STEPS, percent, short } from "./sound.js";

// How long the level stays on screen after it last changed.
const STAY = 1500;
const get = id => document.getElementById(id);
const [card, scale, figure, where] = ["level", "scale", "figure", "where"].map(get);
for (let step = 0; step < STEPS; step++) scale.append(document.createElement("i"));

let [known, staying, leaving] = [undefined, 0, 0];

function draw(sound) {
  const lit = sound ? Math.round(sound.volume * STEPS) : 0;
  [...scale.children].forEach((step, at) => step.classList.toggle("lit", at < lit));
  card.dataset.state = !sound ? "none" : sound.muted ? "muted" : "on";
  figure.textContent = !sound ? "No sound output" : sound.muted ? "Muted" : percent(sound.volume);
  card.ariaLabel = !sound ? "No sound output" : sound.muted ? "Sound muted" : `Volume ${percent(sound.volume)}%`;
}

function show() {
  clearTimeout(staying);
  clearTimeout(leaving);
  delete card.dataset.leaving;
  card.hidden = false;
  staying = setTimeout(() => {
    card.dataset.leaving = "";
    leaving = setTimeout(() => { card.hidden = true; }, 220);
  }, STAY);
}

// The desktop keeps the level. This page puts it on the item in the bar,
// and shows it on screen whenever it changes: by a key, by the popup, or by
// another program. The first reading is not a change, so it only fills the bar.
function heard(sound) {
  const before = known;
  known = sound;
  bar.set(short(sound)).catch(() => {});
  draw(sound);
  if (before === undefined) return;
  const moved = before?.volume !== sound?.volume || before?.muted !== sound?.muted;
  const elsewhere = Boolean(sound) && before?.output !== sound.output;
  // Where the sound plays is said only when that is what changed.
  if (moved || elsewhere) {
    where.textContent = elsewhere ? sound.output ?? "" : "";
    where.hidden = !where.textContent;
    show();
  }
}

function listen() {
  watch("sound", heard, () => {
    // The person turned the access off, and the desktop has told them so.
    // The item goes back to its name.
    known = undefined;
    bar.set("").catch(() => {});
    card.hidden = true;
    // This page runs for as long as the person is signed in, and is not
    // told when they turn the access back on. So it looks, now and then.
    const looking = setInterval(async () => {
      if (await access.state("sound").catch(() => "denied") === "denied") return;
      clearInterval(looking);
      listen();
    }, 5000);
  });
}
listen();
