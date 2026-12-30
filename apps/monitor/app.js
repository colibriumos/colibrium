// Shows how busy this computer is. The desktop asks the person before the first reading.
import { access, watch } from "/desktop.js";

const get = id => document.getElementById(id);
const MINUTE = 60;
const history = { load: [], used: [] };

// The last minute as a ridge line, newest reading on the right.
function ridge(svg, shares) {
  const first = MINUTE - shares.length;
  const points = shares.map((share, i) => `L${first + i},${(100 - 100 * share).toFixed(1)}`);
  const [fill, line] = svg.querySelectorAll("path");
  fill.setAttribute("d", `M${first},100 ${points.join(" ")} L${MINUTE - 1},100 Z`);
  line.setAttribute("d", points.join(" ").replace(/^L/, "M"));
}

function draw({ cpu, memory }) {
  const used = memory.total - memory.available;
  history.load.push(cpu.load);
  history.used.push(used / memory.total);
  for (const readings of Object.values(history)) readings.splice(0, readings.length - MINUTE);
  get("load").textContent = Math.round(100 * cpu.load);
  get("threads").textContent = `Across ${cpu.threads} processor threads`;
  get("used").textContent = (used / 2 ** 30).toFixed(1);
  get("total").textContent = `Of ${(memory.total / 2 ** 30).toFixed(1)} GiB`;
  ridge(get("load-ridge"), history.load);
  ridge(get("used-ridge"), history.used);
}

// Asking for access is one button, so the desktop's question never arrives unannounced.
function gate(reason) {
  get("reason").textContent = reason;
  get("meters").hidden = true;
  get("gate").hidden = false;
  // The button is the only thing to do here, so the keyboard starts on it.
  get("show").focus();
}

// The desktop sends a reading each second while this tile can be seen.
// If it stops, its message says who refused and where to change it.
function read() {
  watch("system.stats", stats => {
    draw(stats);
    get("gate").hidden = true;
    get("meters").hidden = false;
  }, error => gate(error.message));
}

get("show").addEventListener("click", read);

// The desktop asks when the app opens. Only an earlier "no" waits for the button.
if (await access.state("system.stats") !== "denied") read();
else gate("Monitor shows how busy this computer's processor and memory are. The desktop will ask you first.");
