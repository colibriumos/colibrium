import { sound, watch } from "/desktop.js";
import { percent } from "./sound.js";

const get = id => document.getElementById(id);
const [where, volume, figure, muted, trouble] = ["where", "volume", "figure", "muted", "trouble"].map(get);

// The desktop says why when it will not make a change, and so does this card.
function refused(error) {
  trouble.textContent = error.message;
  trouble.hidden = false;
  // The switch goes back to what is true. The slider follows in a moment.
  if (latest) muted.checked = latest.muted;
}
const ask = change => sound.set(change).then(() => { trouble.hidden = true; }, refused);

// While the slider is being moved it leads, by the pointer or by the arrow
// keys, so a level heard back a moment late does not pull it from under the hand.
let [latest, held, moving, stopped] = [null, false, 0, false];
function place() {
  if (!latest || held || moving) return;
  volume.value = percent(latest.volume);
  figure.textContent = `${percent(latest.volume)}%`;
}
volume.addEventListener("pointerdown", () => { held = true; });
for (const done of ["pointerup", "pointercancel", "blur"]) volume.addEventListener(done, () => { held = false; place(); });
volume.addEventListener("input", () => {
  figure.textContent = `${volume.value}%`;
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
    where.textContent = now ? now.output ?? "Sound" : "No sound output";
    if (!now) return void (figure.textContent = "–");
    muted.checked = now.muted;
    place();
  }, error => {
    stopped = true;
    volume.disabled = muted.disabled = true;
    where.textContent = "Sound";
    refused(error);
  });
}
// The desktop keeps this card for a while after it closes. If the person
// has turned the access back on since, it works again the next time it opens.
document.addEventListener("visibilitychange", () => { if (stopped && !document.hidden) listen(); });
listen();
