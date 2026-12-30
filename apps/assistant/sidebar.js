import { ask } from "/kit.js";
import * as desktop from "/desktop.js";
import { listed, plan as check } from "./tools.js";

const find = selector => document.querySelector(selector);
const choose = find("#choose"), refresh = find("#refresh"), picker = find("#agents");
const form = find("form"), input = find("textarea"), send = find("#send");
const thread = find("#thread"), messages = find("#messages"), problem = find("#problem");
const startOver = find("#new"), working = find("#working");
const bridge = window.webkit?.messageHandlers?.colibriumAssistant;
const catalog = {
  claude: ["Claude Code", "sun"], codex: ["Codex", "hexagon"],
  copilot: ["GitHub Copilot", "bot"], pi: ["Pi", "orbit"], hermes: ["Hermes", "feather"]
};
const prompts = [
  "How do I change my Colibrium theme, accent colour and background?",
  "Which Colibrium shortcuts are most useful for managing tiles and workspaces?",
  "Walk me through building a simple Colibrium app with a sidebar tab."
];
const chats = new Map(), pending = new Map();
let serial = 0, active, agents = [], acting = [], usage = {}, asking, checked = 0;
const element = (tag, text, style) => {
  const node = document.createElement(tag);
  if (text) node.textContent = text;
  if (style) node.className = style;
  return node;
};
const icon = name => {
  const node = element("clbr-icon");
  node.setAttribute("name", name);
  return node;
};

// An orbit drawn in the current accent, behind the desktop's own mark.
for (let i = -5; i <= 5; ++i) {
  const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
  const offset = i * 5;
  path.setAttribute("d", "M0 " + (58 + offset) + " C100 " + (134 - offset) + " 220 " + (offset - 6) + " 320 " + (62 + offset));
  path.setAttribute("opacity", String(.43 - Math.abs(i) * .055));
  find("#wings").append(path);
}

window.assistantReply = (id, reply) => {
  const done = pending.get(id);
  pending.delete(id);
  done?.(reply);
};
function call(action, args = {}) {
  const id = ++serial;
  return new Promise(resolve => {
    if (!bridge) return resolve({ error: "Open Assistant in the updated Colibrium drawer." });
    pending.set(id, resolve);
    const message = JSON.stringify({ id, action, ...args });
    if (new TextEncoder().encode(message).length > 512 * 1024) {
      window.assistantReply(id, { error: "This conversation is too long. Start a new chat." });
      return;
    }
    bridge.postMessage(message);
  });
}

// What the agent asks the desktop to do while it answers. A change waits
// here for the person. Nothing an agent sends can answer for them.
const STEPS = 40, WAIT = 120000, LARGEST = 256 * 1024;
const waiting = new Set();
let steps = 0;

// A watched value, read once.
async function value(name) {
  const line = new AbortController();
  try {
    const reply = await fetch("/desktop/watch/" + name, { signal: line.signal });
    if (!reply.ok) throw new Error((await reply.json()).message);
    const text = reply.body.pipeThrough(new TextDecoderStream()).getReader();
    for (let rest = "", part; !(part = await text.read()).done;) {
      rest += part.value;
      const end = rest.indexOf("\n");
      if (end < 0) continue;
      const message = JSON.parse(rest.slice(0, end));
      if (message.error) throw new Error(message.message);
      return message.value;
    }
    throw new Error("The desktop gave no value.");
  } finally {
    line.abort();
  }
}
const desk = { ...desktop, value };

function draw(step) {
  const row = step.row ||= element("div", "", "step");
  const glyph = { ask: "hand", run: step.change ? "pencil" : "eye", done: "check", no: "ban" }[step.state];
  row.dataset.state = step.state;
  row.replaceChildren(icon(glyph), element("span", step.text));
  if (step.why) row.append(element("small", step.why));
  if (step.state === "ask") {
    const answer = element("span", "", "answer"), shown = performance.now();
    const allow = element("button", "Allow", "primary"), later = element("button", "Not now", "plain");
    allow.type = later.type = "button";
    // A click meant for something else, landing as the row appears, is no answer.
    allow.onclick = () => performance.now() - shown > 400 && step.answer(true);
    later.onclick = () => step.answer(false, "You said not now.");
    answer.append(allow, later);
    row.append(answer);
  }
  return row;
}
function settle(step, state, why = "") {
  step.state = state;
  step.why = why;
  draw(step);
  status();
}
function status() {
  if (!asking) return;
  working.querySelector("span").textContent = catalog[active][0] +
    (waiting.size ? " is waiting for your answer…" : " is thinking…");
}
// Asks the person about one change. Resolves to why it was declined, or "".
function approve(step) {
  return new Promise(resolve => {
    const timer = setTimeout(() => step.answer(false, "Nobody answered."), WAIT);
    step.answer = (yes, why = "") => {
      clearTimeout(timer);
      waiting.delete(step);
      step.answer = () => {};
      resolve(yes ? "" : why);
    };
    waiting.add(step);
    settle(step, "ask");
  });
}
async function act(request) {
  if (!asking) throw new Error("Nobody is asking now. Nothing was done.");
  if (request?.list) return listed;
  if (++steps > STEPS) throw new Error("That is too many steps for one question. Stop, and tell the person what is left.");
  const chat = chats.get(active), question = asking;
  const step = { text: "Asked for something the desktop does not offer", state: "run", why: "", at: chat.turns.length + 1 };
  chat.steps.push(step);
  messages.append(draw(step));
  thread.scrollTop = thread.scrollHeight;
  try {
    const call = check(request?.name, request?.input);
    step.text = call.title;
    step.change = call.change;
    step.text = await call.says(desk);
    if (call.change) {
      const declined = await approve(step);
      if (declined) throw new Error(declined + " Nothing was changed. Do not try it again unless the person asks.");
      if (asking !== question) throw new Error("The question ended. Nothing was changed.");
      settle(step, "run");
    }
    const result = await call.run(desk);
    settle(step, "done");
    return result ?? null;
  } catch (error) {
    settle(step, "no", String(error.message || "The desktop refused.").split(" Nothing was changed.")[0]);
    throw error;
  }
}
window.assistantTool = async (number, request) => {
  let reply;
  try {
    reply = { ok: await act(request) };
  } catch (error) {
    reply = { error: String(error?.message || "The desktop refused.").slice(0, 500) };
  }
  let message = JSON.stringify({ id: number, action: "tool", reply });
  if (new TextEncoder().encode(message).length > LARGEST) {
    message = JSON.stringify({ id: number, action: "tool", reply: { error: "That is too much to give back at once." } });
  }
  bridge?.postMessage(message);
};

function reset(value) {
  if (!value) return "";
  const date = new Date(typeof value === "number" ? value * 1000 : value);
  const minutes = Math.ceil((date - Date.now()) / 60000);
  if (!Number.isFinite(minutes)) return "";
  if (minutes <= 0) return "Refresh";
  if (minutes >= 1440) return Math.floor(minutes / 1440) + "d " + Math.floor(minutes % 1440 / 60) + "h";
  if (minutes >= 60) return Math.floor(minutes / 60) + "h " + minutes % 60 + "m";
  return minutes + "m";
}
function plan(id) {
  const name = usage[id]?.plan || "";
  return ({ prolite: "Pro Lite", max: "Max", pro: "Pro", plus: "Plus" })[name] || name;
}
function renderLimits() {
  const box = find("#limits"), data = usage[active];
  box.replaceChildren();
  if (!active) return;
  if (!data) return box.append(element("p", "Checking usage…"));
  if (data.note) box.append(element("p", data.note));
  if (["pi", "hermes"].includes(active)) box.append(element("p", "Uses the CLI’s provider. Its billing settings apply."));
  for (const { label, percent, reset: until } of data.limits || []) {
    const row = element("div", "", "usage");
    const time = element("time", reset(until)), track = element("div", "", "track");
    if (time.textContent) time.title = "Resets " + new Date(typeof until === "number" ? until * 1000 : until).toLocaleString();
    track.style.setProperty("--used", percent + "%");
    track.append(element("i"));
    row.classList.toggle("full", percent >= 100);
    row.title = label + " · " + percent + "% used" + (time.title ? " · " + time.title : "");
    row.setAttribute("aria-label", row.title);
    row.append(element("span", label), track, element("b", percent + "%"), time);
    box.append(row);
  }
}

function renderAgents() {
  const [name, glyph] = catalog[active] || ["No CLI found", "circle-alert"];
  choose.querySelector("strong").textContent = name;
  choose.querySelector("clbr-icon").setAttribute("name", glyph);
  const badge = choose.querySelector(".plan");
  badge.textContent = plan(active);
  badge.hidden = !badge.textContent;
  choose.ariaLabel = name + " · Choose agent";
  picker.replaceChildren();
  for (const id of agents) {
    const [name, glyph] = catalog[id], button = element("button", "", "agent");
    button.setAttribute("aria-pressed", String(id === active));
    button.append(icon(glyph), element("strong", name));
    if (plan(id)) button.append(element("span", plan(id), "plan"));
    if (id === active) button.append(icon("check"));
    const summary = usage[id]?.limits?.map(row => row.label + " " + row.percent + "%").join(" · ");
    if (summary || usage[id]?.note) button.append(element("small", summary || usage[id].note));
    button.onclick = () => {
      picker.hidePopover();
      if (active) chats.get(active).draft = input.value;
      activate(id);
      input.focus();
    };
    picker.append(button);
  }
  const missing = Object.keys(catalog).filter(id => !agents.includes(id));
  if (missing.length) picker.append(element("p", "Not detected · " + missing.map(id => catalog[id][0]).join(", ")));
  renderLimits();
}

const preferences = new Map();
const modelButton = find("#model"), effortButton = find("#effort");
const modelMenu = find("#models"), effortMenu = find("#efforts"), filter = find("#filter");
const effortNames = {
  "": "Default", off: "Off", none: "None", minimal: "Minimal", low: "Low",
  medium: "Medium", high: "High", xhigh: "Extra high", max: "Max", ultra: "Ultra"
};

function settings() {
  const models = usage[active]?.models || [];
  const selection = preferences.get(active) || { model: "", effort: "" };
  let model = models.find(item => item.id === selection.model);
  if (!model && selection.model && active === "hermes") {
    model = { id: selection.model, name: selection.model, efforts: models[0]?.efforts || [] };
  }
  model ||= models[0];
  const effort = model?.efforts.includes(selection.effort) ? selection.effort : "";
  return { models, model, effort };
}

function showSettings() {
  const { models, model, effort } = settings();
  const manual = active === "hermes";
  modelButton.disabled = Boolean(asking) || (!manual && models.length < 2);
  modelButton.querySelector("span").textContent = model?.name || "Model";
  modelButton.title = modelButton.ariaLabel = model
    ? "Model · " + model.name + (model.id ? "" : " (CLI default)") : "Model list unavailable";
  const supported = Boolean(model?.efforts.length);
  effortButton.disabled = Boolean(asking) || !supported;
  effortButton.querySelector("span").textContent = effort ? effortNames[effort] : "Effort";
  effortButton.title = effortButton.ariaLabel = supported
    ? "Reasoning effort · " + effortNames[effort] : "No effort options reported for this model";
  effortButton.classList.toggle("override", Boolean(effort));
}

function option(label, selected, select, note = "") {
  const button = element("button");
  button.type = "button";
  button.setAttribute("aria-pressed", String(selected));
  button.append(element("span", label));
  if (note) button.append(element("small", note));
  if (selected) button.append(icon("check"));
  button.onclick = () => {
    if (asking) return;
    select();
    button.closest("[popover]").hidePopover();
    showSettings();
    input.focus();
  };
  return button;
}

function modelOptions() {
  const { models, model, effort } = settings();
  const list = modelMenu.querySelector(".choices");
  const query = filter.value.trim();
  list.replaceChildren();
  const select = item => preferences.set(active, {
    model: item.id, effort: item.efforts.includes(effort) ? effort : ""
  });
  for (const item of models) {
    if (query && !(item.name + " " + item.id).toLowerCase().includes(query.toLowerCase())) continue;
    const button = option(item.id ? item.name : "CLI default", model?.id === item.id,
      () => select(item), !item.id && item.name !== "Default" ? item.name : "");
    button.title = item.id || "Use the CLI’s default model";
    list.append(button);
  }
  if (active === "hermes" && /^[a-zA-Z0-9][a-zA-Z0-9_+./:-]{0,159}$/.test(query)
      && !query.includes("..") && !models.some(item => item.id === query)) {
    list.append(option("Use " + query, false, () => preferences.set(active, { model: query, effort: "" })));
  }
  if (!list.childElementCount) list.append(element("p", "No matching models"));
}
filter.oninput = modelOptions;
filter.onkeydown = event => {
  const first = modelMenu.querySelector("button");
  if (event.key === "Enter" && !event.isComposing) first?.click();
  if (event.key === "ArrowDown") {
    event.preventDefault();
    first?.focus();
  }
};

function effortOptions() {
  const { model, effort } = settings();
  const list = effortMenu.querySelector(".choices");
  list.replaceChildren();
  for (const level of ["", ...model.efforts]) {
    const button = option(effortNames[level], level === effort, () => {
      preferences.set(active, { model: model.id, effort: level });
    });
    if (level) {
      const scale = element("span", "", "scale");
      const steps = model.efforts.filter(id => !["off", "none"].includes(id));
      for (let i = 0; i < steps.length; i++) {
        scale.append(element("i", "", i <= steps.indexOf(level) ? "lit" : ""));
      }
      button.prepend(scale);
    } else button.prepend(icon("gauge"));
    list.append(button);
  }
}

for (const [trigger, menu] of [[modelButton, modelMenu], [effortButton, effortMenu]]) {
  function position() {
    const rect = trigger.getBoundingClientRect();
    const bottom = innerHeight - rect.top + 6;
    menu.style.bottom = bottom + "px";
    menu.style.maxHeight = "min(26rem, " + (rect.top - 12) + "px)";
    menu.style.left = Math.max(4, Math.min(rect.left, innerWidth - menu.offsetWidth - 4)) + "px";
  }
  menu.addEventListener("beforetoggle", event => {
    if (event.newState !== "open") return;
    if (menu === modelMenu) {
      filter.value = "";
      filter.hidden = settings().models.length < 8 && active !== "hermes";
      filter.placeholder = active === "hermes" ? "Find or enter model ID" : "Find a model";
      modelOptions();
    } else effortOptions();
    menu.style.bottom = innerHeight - trigger.getBoundingClientRect().top + 6 + "px";
  });
  menu.addEventListener("toggle", () => {
    if (!menu.matches(":popover-open")) return;
    position();
    const selected = menu.querySelector('[aria-pressed="true"]');
    selected?.scrollIntoView({ block: "nearest" });
    if (menu === modelMenu && !filter.hidden) filter.focus();
    else selected?.focus();
  });
  menu.onkeydown = event => {
    if (event.target === filter || !["ArrowUp", "ArrowDown"].includes(event.key)) return;
    event.preventDefault();
    const next = event.key === "ArrowDown" ? event.target.nextElementSibling : event.target.previousElementSibling;
    next?.focus();
  };
  new ResizeObserver(() => {
    if (menu.matches(":popover-open")) position();
  }).observe(form);
}

function controls() {
  showSettings();
  send.disabled = !asking && (!active || !input.value.trim());
  send.title = send.ariaLabel = asking ? "Stop reply" : "Send message";
  send.firstElementChild.setAttribute("name", asking ? "square" : "arrow-up");
  input.disabled = !active;
  choose.disabled = Boolean(asking);
  startOver.disabled = Boolean(asking) || !active || !(messages.childElementCount || input.value);
  working.hidden = !asking;
  refresh.disabled = Boolean(asking) || refresh.ariaBusy === "true";
}
function fit() {
  input.style.height = "auto";
  input.style.height = input.scrollHeight + "px";
  controls();
}
function activate(id) {
  active = id;
  if (id && !chats.has(id)) chats.set(id, { turns: [], steps: [], draft: "" });
  const chat = chats.get(id);
  messages.replaceChildren();
  // What the agent did shows before the answer it belongs to.
  for (const [index, text] of (chat?.turns || []).entries()) {
    for (const step of chat.steps) if (step.at === index) messages.append(draw(step));
    add(text, index % 2 === 0);
  }
  for (const step of chat?.steps || []) if (step.at >= chat.turns.length) messages.append(draw(step));
  input.value = chat?.draft || "";
  find("#welcome").hidden = Boolean(chat?.turns.length || chat?.steps.length);
  find("#ideas").hidden = !active;
  find("h1").textContent = active ? "How can I help?" : "Connect an agent";
  reach();
  problem.hidden = true;
  renderAgents();
  fit();
  thread.scrollTop = thread.scrollHeight;
}
// Says whether the chosen agent can change the desktop, or only advise.
function reach() {
  const acts = acting.includes(active);
  find("#welcome p").textContent = !active ? "Install and sign in to Claude Code, Codex, GitHub Copilot, Pi or Hermes, then refresh." :
    acts ? "Ask me to change your desktop, or how it works." : "Ask me about your Colibrium desktop.";
  find("#reach").textContent = acts
    ? "This agent can read and change the theme, background, volume, text size, brightness, shortcuts and sleep times, and open apps. You allow each change here first. Your CLI handles sign-in and sends the conversation to its provider."
    : "Advice only. This agent has no Colibrium controls here. Your CLI handles sign-in and sends the conversation to its provider.";
}
async function scan() {
  if (refresh.ariaBusy === "true" || asking) return;
  refresh.ariaBusy = "true";
  refresh.disabled = true;
  const found = await call("scan");
  if (asking) {
    refresh.ariaBusy = "false";
    controls();
    return;
  }
  agents = (found.agents || []).filter(id => Object.hasOwn(catalog, id));
  acting = (found.acts || []).filter(id => agents.includes(id));
  reach();
  if (!active || !agents.includes(active)) {
    if (active) chats.get(active).draft = input.value;
    activate(agents[0]);
  }
  if (found.error) showError(found.error);
  if (agents.length) {
    const result = await call("usage");
    usage = result.usage || Object.fromEntries(agents.map(id => [id, { note: result.error || "Usage unavailable" }]));
    renderAgents();
  }
  checked = Date.now();
  refresh.ariaBusy = "false";
  controls();
}

function showError(text) {
  problem.textContent = text;
  problem.hidden = false;
  thread.scrollTop = thread.scrollHeight;
}

// Treat every answer as text, including any embedded HTML.
function format(node, text) {
  for (const [index, part] of text.split("```").entries()) {
    if (index % 2) {
      node.append(element("pre", part.replace(/^[\w+-]*\n/, "").trimEnd()));
      continue;
    }
    for (const piece of part.split(/(\x60[^\x60\n]+\x60|\*\*[^*\n]+\*\*)/)) {
      if (piece.startsWith("**") && piece.endsWith("**")) node.append(element("strong", piece.slice(2, -2)));
      else if (piece.startsWith("`") && piece.endsWith("`")) node.append(element("code", piece.slice(1, -1)));
      else node.append(document.createTextNode(piece.replace(/^#{1,4} /gm, "").replace(/^[-*] /gm, "• ")));
    }
  }
}
function add(text, user) {
  const line = element("div", "", user ? "turn you" : "turn");
  if (user) line.textContent = text;
  else {
    const [name, glyph] = catalog[active], by = element("strong", name, "by");
    by.prepend(icon(glyph));
    line.append(by);
    format(line, text);
  }
  messages.append(line);
  return line;
}

form.onsubmit = async event => {
  event.preventDefault();
  if (asking) {
    const id = asking;
    bridge.postMessage(JSON.stringify({ id: ++serial, action: "stop" }));
    window.assistantReply(id, { error: "Reply stopped." });
    return;
  }
  const text = input.value.trim();
  if (!text || !active) return;
  const chat = chats.get(active);
  problem.hidden = find("#welcome").hidden = true;
  const question = add(text, true);
  input.value = chat.draft = "";
  working.querySelector("span").textContent = catalog[active][0] + " is thinking…";
  const { model, effort } = settings();
  const result = call("ask", { agent: active, model: model?.id || "", effort, turns: [...chat.turns.slice(-12), text] });
  asking = serial;
  steps = 0;
  fit();
  thread.scrollTop = thread.scrollHeight;
  const reply = await result;
  asking = null;
  // A change nobody answered is not made once the answer is here.
  for (const step of [...waiting]) step.answer(false, "The question ended.");
  if (reply.answer) {
    chat.turns.push(text, reply.answer);
    const answer = add(reply.answer, false);
    working.hidden = true;
    answer.scrollIntoView({ block: "start" });
  } else {
    question.remove();
    input.value = input.value ? text + "\n" + input.value : text;
    showError(reply.error || "No reply from the agent.");
  }
  fit();
  input.focus();
};
input.oninput = fit;
input.onkeydown = event => {
  if (event.key !== "Enter" || event.shiftKey || event.isComposing) return;
  event.preventDefault();
  if (!asking) form.requestSubmit();
};
find("#ideas").querySelectorAll("button").forEach((button, i) => {
  button.onclick = () => {
    input.value = prompts[i];
    fit();
    input.focus();
  };
});
startOver.onclick = async () => {
  if (!await ask({ title: "Start a new conversation?", text: "This clears the conversation with " + catalog[active][0] + " from this drawer.", act: "Start new" })) return;
  chats.delete(active);
  activate(active);
  input.focus();
};
refresh.onclick = scan;
function resume() {
  if (!document.hidden) {
    renderLimits();
    if (Date.now() - checked > 300000) scan();
  }
}
document.addEventListener("visibilitychange", resume);
setInterval(resume, 60000);
scan();
