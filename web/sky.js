// Generate the scene once. Only opacity and transforms animate.
const get = id => document.getElementById(id);
let seed = 7100;
function random() {
  seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
  return seed / 4294967296;
}

for (let i = 0; i < 90; i++) {
  const star = document.createElement("i");
  star.style.cssText = `left:${random()*100}%;top:${random()*32}%;
    --size:${.06 + random()*.17}vh;animation-delay:-${random()*10}s;
    animation-duration:${2 + random()*4}s`;
  get("stars").append(star);
}

for (let layer = 0; layer < 3; layer++) {
  let strokes = "";
  for (let i = 0; i < 95; i++) {
    const d = random() ** 1.5;
    // The streak widens toward the viewer but stays on the open water.
    const reach = Math.min(70 + 300*d, 225);
    const width = 4 + random() * 115 * (1 - d);
    const x = 250 + (random() - .5) * (2*reach - width) - width/2;
    strokes += `<rect x="${x}" y="${d*360}" width="${width}" height="${1+random()*3}"
      rx="2" opacity="${(1-d)*random()}"/>`;
  }
  // Each glint fades out at both ends, so the streak needs no clipping edge.
  get("reflection").insertAdjacentHTML("beforeend", `
    <svg viewBox="0 0 500 360" preserveAspectRatio="none" fill="url(#glint${layer})"
      style="animation-delay:-${layer*2.4}s;animation-duration:${3+layer*.65}s">
      <linearGradient id="glint${layer}">
        <stop stop-color="#fff1aa" stop-opacity="0"/>
        <stop offset=".3" stop-color="#fff1aa"/><stop offset=".7" stop-color="#fff1aa"/>
        <stop offset="1" stop-color="#fff1aa" stop-opacity="0"/>
      </linearGradient>${strokes}</svg>`);
}

// Subdivide the hand-placed summits with progressively finer rock detail.
let summit;
function ridge(x, y, end, height, roughness) {
  summit = Math.min(summit, height);
  if (end - x < 3) return `L${end.toFixed(1)} ${height.toFixed(1)}`;
  const mid = (x + end) / 2;
  const peak = (y + height) / 2 + (random() - .5) * roughness;
  return ridge(x,y,mid,peak,roughness*.57) + ridge(mid,peak,end,height,roughness*.57);
}
const ranges = [
  ["#ba5778", 714, [405, 397, 531, 486, 576, 640, 615, 546, 513, 438, 475, 341, 320]],
  ["#803e76", 739, [365, 477, 431, 512, 617, 686, 702, 635, 560, 513, 528, 472, 368]],
  ["#4a2a66", 770, [488, 495, 571, 539, 666, 735, 829, 722, 662, 568, 462, 386, 407]],
  ["#241b4a", 807, [344, 449, 506, 639, 698, 809, 938, 825, 761, 685, 565, 574, 498]],
  ["#111132", 851, [631, 652, 734, 772, 818, 894, 956, 929, 847, 795, 765, 657, 585]],
];
// Each range is its own element, only as tall as its ridge. WebKit can then
// slide it on the GPU for parallax. Shapes inside one SVG repaint on the CPU.
// The box ends at the shoreline so the distant valley opens onto the lake.
const layers = ranges.map(([color, shore, peaks], i) => {
  summit = peaks[0];
  let path = `M-60 ${peaks[0]}`;
  for (let j = 1; j < peaks.length; j++) {
    const x = (j-1)*170 - 60;
    path += ridge(x, peaks[j-1], x+170, peaks[j], 65 + i*6);
  }
  const top = Math.floor(summit) - 2;
  get("mountains").insertAdjacentHTML("beforeend", `
    <svg viewBox="-60 ${top} 2040 ${shore - top}" preserveAspectRatio="none" aria-hidden="true"
      style="top:${top/10.8}%;height:${(shore - top)/10.8}%">
      <path fill="${color}" d="${path}V${shore}H-60Z"/></svg>`);
  return get("mountains").lastElementChild;
});

// The motion is written as CSS animations, but this clock advances them.
// Every change costs one full-screen composite in WebKit, GTK and the
// compositor, however small it is, so all of them move together at a rate
// chosen for the scene. Drifting water and stars look the same at 30 as at 60.
const AMBIENT_FPS = 30;
const ambient = document.getAnimations();
ambient.forEach(animation => animation.pause());
let frame = 0, last = 0, time = 0;
function advance(now) {
  frame = requestAnimationFrame(advance);
  const elapsed = now - last;
  if (elapsed < 1000 / AMBIENT_FPS - 2) return;
  last = now;
  // Continue from where the motion stopped after a pause or a dark screen.
  time += Math.min(elapsed, 100);
  for (const animation of ambient) animation.currentTime = time;
}

// The scene rests when the person asks for it, or when the host says windows
// cover most of the screen. A resting scene draws nothing.
const reduced = matchMedia("(prefers-reduced-motion: reduce)");
let resting = reduced.matches, covered = false;
function pause(value) {
  document.body.classList.toggle("paused", value);
  cancelAnimationFrame(frame);
  frame = value ? 0 : requestAnimationFrame(advance);
}
function rest() {
  pause(resting || covered);
}
rest();
reduced.onchange = () => { resting = reduced.matches; rest(); };
document.addEventListener("click", () => { resting = !resting; rest(); });
addEventListener("covered", event => { covered = event.detail; rest(); });
// Apply the newest pointer position once per frame, however fast it arrives.
let pointer = null;
document.addEventListener("pointermove", event => {
  if (document.body.classList.contains("paused")) return;
  if (!pointer) requestAnimationFrame(parallax);
  pointer = event;
});
function parallax() {
  const x = pointer.clientX / innerWidth - .5;
  const y = pointer.clientY / innerHeight - .5;
  pointer = null;
  get("sun").style.transform = `translate(${x*.6}vw,${y*.6}vh)`;
  layers.forEach((layer, i) => {
    layer.style.transform = `translate(${-x*(i+1)*8}px,${-y*(i+1)*3}px)`;
  });
}
requestAnimationFrame(() => requestAnimationFrame(() => {
  document.title = `ready ${innerWidth}x${innerHeight} @${devicePixelRatio} ${Date.now()}`;
}));
