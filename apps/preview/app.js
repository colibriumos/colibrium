// Preview: shows the picture or the PDF it was opened with.
//
// The desktop hands this page one file: its name, its kind and an address
// to read it from. The page cannot name a file or look into a folder. A
// picture is an <img>. A PDF is drawn by pdf.js, which comes with the app
// (see pdfjs/), one page at a time as each comes near the view.
import { files } from "/desktop.js";
import { ask, note } from "/kit.js";
import { fit, percent, readingPage, short, step, turned, under } from "./zoom.js";

const stage = document.querySelector("#stage");
const place = document.querySelector("#place");
const tools = document.querySelector("#tools");
const fitButton = document.querySelector("#fit");
const fullscreen = document.querySelector("#fullscreen");
let info = "";
const make = (tag, set = {}, ...inside) => {
  const made = Object.assign(document.createElement(tag), set);
  made.append(...inside);
  return made;
};

// What shows now: { most, fits(), show(size, at) }. `size` is how large it
// is drawn, 1 being its own size, and `fitted` whether it follows the tile.
let view = null, size = 1, fitted = true;

/** The room a thing has: the stage without the space kept around it. */
function room() {
  const around = getComputedStyle(stage);
  return {
    width: stage.clientWidth - parseFloat(around.paddingLeft) - parseFloat(around.paddingRight),
    height: stage.clientHeight - parseFloat(around.paddingTop) - parseFloat(around.paddingBottom),
  };
}

function label() {
  const next = fitted ? "Show at 100% (1)" : "Fit the window (0)";
  fitButton.ariaPressed = String(fitted);
  fitButton.title = `${document.title} · ${info} · ${percent(size)}\n${next}`;
  fitButton.ariaLabel = `${percent(size)}. ${next}`;
}

/** Draws at a size the person chose, keeping the place `at` where it is. */
function zoom(to, at) {
  if (!view) return;
  fitted = false;
  size = to;
  view.show(size, at);
  label();
}

/** Draws as large as fits the tile, and follows it from now on. */
function refit() {
  if (!view) return;
  fitted = true;
  size = view.fits();
  view.show(size);
  label();
}

/** Scrolls so that the part of `box` that was at `at` is there again after it changed size. */
function hold(box, at, change) {
  const before = box.getBoundingClientRect();
  change();
  if (!at || !before.width || !before.height) return;
  const after = box.getBoundingClientRect();
  stage.scrollLeft += after.left + (at.x - before.left) / before.width * after.width - at.x;
  stage.scrollTop += after.top + (at.y - before.top) / before.height * after.height - at.y;
}

/** A sentence in place of the file: nothing is open, or why it cannot be shown. */
function say(label, detail, empty = false) {
  view = null;
  tools.hidden = true;
  document.querySelector("#jump").hidePopover();
  stage.className = "says";
  stage.style.removeProperty("--zoom");
  const art = empty ? make("div", { className: "prints" }) : make("clbr-icon");
  if (!empty) art.setAttribute("name", "file-warning");
  const glyph = make("clbr-icon");
  glyph.setAttribute("name", "folder-open");
  const other = make("button", { className: "primary", type: "button" }, glyph, "Open file", make("kbd", {}, "Ctrl O"));
  other.addEventListener("click", pick);
  stage.replaceChildren(make("section", {}, art, make("h1", {}, label), make("p", {}, detail), other));
  other.focus({ preventScroll: true });
}

/**
 * The person picks another file, in the desktop's own window. It takes
 * the place of the one that shows, and the page starts again with it.
 */
let picking = false;
async function pick() {
  if (picking) return;
  picking = true;
  try {
    if (await files.pick()) location.reload();
  } catch (error) {
    say("This file cannot be shown", error.message);
  } finally { picking = false; }
}

/**
 * A picture. Its own size is counted in the screen's dots, as the page is
 * told them, so that a screenshot is not blown up at 100%. At a scale that
 * is not a whole number the page is told the next whole one: at 1.5 a
 * picture at 100% is three quarters of dot for dot.
 */
async function picture(file) {
  const drawn = file.type === "image/svg+xml";
  const image = make("img", { alt: file.name, draggable: false });
  await new Promise((loaded, failed) => {
    image.addEventListener("load", loaded, { once: true });
    image.addEventListener("error", () => failed(new Error("the picture did not load")), { once: true });
    image.src = file.address;
  });
  // A file that is cut short still loads. Drawing it is what fails.
  await image.decode();
  // A drawing with no size of its own gets the size any page gives one.
  const wide = image.naturalWidth || 300, tall = image.naturalHeight || 150;
  const dots = () => window.devicePixelRatio || 1;
  const format = file.type.slice(6).split("+")[0].toUpperCase();
  info = drawn ? "SVG" : `${format} · ${wide} × ${tall}`;
  stage.className = "picture";
  stage.replaceChildren(image);
  fitButton.querySelector("clbr-icon").setAttribute("name", "scaling");
  fullscreen.hidden = false;
  return {
    fits: () => fit(wide / dots(), tall / dots(), room(), document.fullscreenElement || drawn ? 8 : 1),
    show(to, at) {
      hold(image, at, () => {
        image.style.width = `${wide / dots() * to}px`;
        image.style.height = `${tall / dots() * to}px`;
      });
      // Far in, a photo's dots are shown as they are and not smoothed.
      image.classList.toggle("dots", !drawn && !fitted && to >= 3);
      stage.classList.toggle("moves", stage.scrollWidth > stage.clientWidth || stage.scrollHeight > stage.clientHeight);
    },
  };
}

/** pdf.js, loaded only when a PDF is opened. */
async function library() {
  const lib = await import("./pdfjs/pdf.min.mjs");
  const base = new URL("./pdfjs/", import.meta.url).href;
  const source = `${base}pdf.worker.min.mjs`;
  lib.GlobalWorkerOptions.workerSrc = source;
  // The reading is done off the page's own thread. The worker says so when
  // it is up. Where it cannot start, the same code runs in the page.
  const worker = await new Promise(resolve => {
    try {
      const made = new Worker(source, { type: "module" });
      const end = up => { clearTimeout(late); resolve(up ? made : (made.terminate(), null)); };
      const late = setTimeout(() => end(false), 5000);
      made.addEventListener("message", () => end(true), { once: true });
      made.addEventListener("error", () => end(false), { once: true });
    } catch { resolve(null); }
  });
  if (worker) lib.GlobalWorkerOptions.workerPort = worker;
  else globalThis.pdfjsWorker = await import("./pdfjs/pdf.worker.min.mjs");
  return { lib, base };
}

// A PDF's own unit is 1/72 inch and the page's is 1/96 inch.
const UNITS = 96 / 72;
// The most dots one page is drawn with. Past it a page is drawn softer.
const MOST = 4096 * 4096;

async function pdf(file) {
  const waits = setTimeout(() => { stage.className = "says"; stage.replaceChildren(make("p", { className: "waits", textContent: "Opening…" })); }, 400);
  let doc, lib;
  try {
    const [loaded, answer] = await Promise.all([library(), fetch(file.address)]);
    if (!answer.ok) throw new Error(`reading it gave ${answer.status}`);
    lib = loaded.lib;
    const task = lib.getDocument({
      data: await answer.arrayBuffer(),
      cMapUrl: `${loaded.base}cmaps/`, cMapPacked: true,
      standardFontDataUrl: `${loaded.base}standard_fonts/`,
      iccUrl: `${loaded.base}iccs/`,
      // The page's rules allow no WebAssembly, so the image readers written in plain JavaScript are used.
      wasmUrl: `${loaded.base}wasm/`, useWasm: false,
    });
    // Backing out of the password ends the opening, whatever the reader does then.
    let leave;
    const left = new Promise((_, refuse) => { leave = refuse; });
    task.onPassword = async (give, why) => {
      const wrong = why === lib.PasswordResponses.INCORRECT_PASSWORD;
      const word = await ask({
        title: wrong ? "That password did not open it" : `${short(file.name, 30)} is locked`,
        text: "This PDF opens with a password.", field: { label: "Password", type: "password" }, act: "Open",
      });
      if (word !== null) return give(word);
      leave(Object.assign(new Error("no password was given"), { name: "PasswordException" }));
      task.destroy().catch(() => {});
    };
    task.promise.catch(() => {});
    doc = await Promise.race([task.promise, left]);
  } finally { clearTimeout(waits); }

  // Every page starts with the first one's size and gets its own when it is
  // read: the first forty before anything shows, the rest behind what shows.
  const first = await doc.getPage(1);
  const start = first.getViewport({ scale: UNITS });
  const sheets = Array.from({ length: doc.numPages }, (_, at) => {
    const sheet = { number: at + 1, page: at ? null : first, canvas: null, drawn: null, task: null, wide: 0, tall: 0 };
    sheet.box = make("div", { className: "sheet", role: "img", ariaLabel: `Page ${at + 1}` });
    return sheet;
  });
  const measure = (sheet, box) => {
    if (sheet.wide === box.width && sheet.tall === box.height) return;
    Object.assign(sheet, { wide: box.width, tall: box.height });
    sheet.box.style.setProperty("--w", box.width);
    sheet.box.style.setProperty("--h", box.height);
    tops = null;
  };
  let tops = null;
  const begins = () => tops ??= sheets.map(sheet => sheet.box.offsetTop);
  for (const sheet of sheets) measure(sheet, start);
  const read = async sheet => {
    sheet.page ??= await doc.getPage(sheet.number);
    measure(sheet, sheet.page.getViewport({ scale: UNITS }));
  };
  await Promise.all(sheets.slice(0, 40).map(read));
  let widest = Math.max(...sheets.map(sheet => sheet.wide));
  stage.className = "pages";
  stage.replaceChildren(...sheets.map(sheet => sheet.box));

  const near = new Set();
  const want = () => `${size}@${window.devicePixelRatio || 1}`;
  const drop = sheet => {
    sheet.task?.cancel();
    if (sheet.canvas) sheet.canvas.width = sheet.canvas.height = 0;
    sheet.box.replaceChildren();
    Object.assign(sheet, { canvas: null, drawn: null });
    sheet.page?.cleanup();
  };

  async function paint(sheet) {
    await read(sheet);
    const wanted = want(), dots = window.devicePixelRatio || 1;
    const viewport = sheet.page.getViewport({ scale: UNITS * size });
    const out = dots * Math.min(1, Math.sqrt(MOST / (viewport.width * viewport.height * dots * dots)));
    const canvas = make("canvas", { width: Math.floor(viewport.width * out), height: Math.floor(viewport.height * out) });
    sheet.task = sheet.page.render({ canvas, viewport, transform: out === 1 ? undefined : [out, 0, 0, out, 0, 0] });
    try {
      await sheet.task.promise;
    } catch (error) {
      if (error instanceof lib.RenderingCancelledException) return;
      console.error(`page ${sheet.number} could not be drawn`, error);
      sheet.drawn = wanted;
      sheet.box.classList.add("broken");
      return;
    } finally { sheet.task = null; }
    // Drawn dot for dot: the canvas is as large on screen as it has dots.
    canvas.style.width = `${canvas.width / dots}px`;
    canvas.style.height = `${canvas.height / dots}px`;
    if (sheet.canvas) sheet.canvas.width = sheet.canvas.height = 0;
    sheet.box.replaceChildren(canvas);
    Object.assign(sheet, { canvas, drawn: wanted });
  }

  // One page is drawn at a time, the one nearest the middle of the view
  // first. A page that left the view gives its picture back.
  let drawing = false;
  async function draw() {
    if (drawing) return;
    drawing = true;
    try {
      while (still) {
        for (const sheet of sheets) if (sheet.canvas && !near.has(sheet)) drop(sheet);
        const middle = stage.scrollTop + stage.clientHeight / 2, begin = begins();
        const far = sheet => Math.abs(begin[sheet.number - 1] + sheet.box.offsetHeight / 2 - middle);
        const [next] = [...near].filter(sheet => sheet.drawn !== want()).sort((a, b) => far(a) - far(b));
        if (!next) break;
        await paint(next);
      }
    } finally { drawing = false; }
  }
  // While the size is still changing nothing is drawn: each try would be thrown away.
  let soon = 0, still = true;
  const later = (after = 60) => { clearTimeout(soon); soon = setTimeout(() => { still = true; draw(); }, after); };

  const watch = new IntersectionObserver(seen => {
    for (const each of seen) {
      const sheet = sheets.find(sheet => sheet.box === each.target);
      if (each.isIntersecting) near.add(sheet); else near.delete(sheet);
    }
    later();
  }, { root: stage, rootMargin: "100% 0px" });
  for (const sheet of sheets) watch.observe(sheet.box);

  const pages = document.querySelector("#pages");
  const page = document.querySelector("#page"), chooser = document.querySelector("#jump");
  const previous = document.querySelector("#previous"), next = document.querySelector("#next");
  const count = sheets.length;
  info = count === 1 ? "PDF · 1 page" : `PDF · ${count} pages`;
  pages.hidden = count === 1;
  place.max = count;
  document.querySelector("#total").textContent = `of ${count}`;
  let current = 0, jump = null;
  const tell = () => {
    // At either end a short page may never reach the middle. Remember an
    // explicit choice until the viewport moves, even if all pages fit.
    if (jump?.top !== stage.scrollTop) jump = null;
    const number = jump?.number ?? readingPage(begins(), stage.scrollTop, stage.clientHeight, stage.scrollHeight);
    if (current === number) return;
    current = number;
    page.title = page.ariaLabel = `Page ${current} of ${count} · Go to page (Ctrl+G)`;
    previous.disabled = current === 1;
    next.disabled = current === count;
  };
  const go = number => {
    const sheet = sheets[number - 1];
    if (sheet) {
      const top = begins()[number - 1];
      stage.scrollTop = top - Math.max(parseFloat(getComputedStyle(stage).paddingTop),
        (stage.clientHeight - sheet.box.offsetHeight) / 2);
      jump = { number, top: stage.scrollTop };
    }
    stage.focus({ preventScroll: true });
    tell();
  };
  previous.onclick = () => go(current - 1);
  next.onclick = () => go(current + 1);
  chooser.onbeforetoggle = event => {
    if (event.newState === "open") place.value = current;
  };
  // WebKit puts the caret at the start after autofocus has finished.
  chooser.ontoggle = event => {
    if (event.newState === "open") place.select();
  };
  chooser.onsubmit = event => {
    event.preventDefault();
    const target = Number(place.value);
    chooser.hidePopover();
    go(target);
  };
  if (count > 1) window.addEventListener("keydown", event => {
    if (!view || !event.ctrlKey || event.altKey || event.metaKey || event.shiftKey || event.key.toLowerCase() !== "g") return;
    event.preventDefault();
    if (!chooser.matches(":popover-open")) page.click();
    else { place.focus(); place.select(); }
  });
  let told = 0;
  stage.addEventListener("scroll", () => { told ||= requestAnimationFrame(() => { told = 0; tell(); }); }, { passive: true });

  const shown = {
    tell,
    // The widest page fits by its width, so no page is cut at the side. It
    // grows a little past its own size in a wide tile and no further.
    fits: () => fit(widest, 1, { width: room().width, height: Infinity }, 1.25),
    show(to, at) {
      // The page under the place keeps it. With no place given, the one at
      // the top of the view does, and a view that is at the very top stays there.
      const frame = stage.getBoundingClientRect();
      const from = at ?? (stage.scrollTop > 0 ? { x: frame.left + stage.clientWidth / 2, y: frame.top } : null);
      const held = sheets[under(begins(), stage.scrollTop + (from?.y ?? frame.top) - frame.top)];
      still = false;
      hold(held.box, from, () => { stage.style.setProperty("--zoom", to); tops = null; });
      // What is drawn stretches to the new size at once and is drawn again, sharp, when the size settles.
      for (const sheet of sheets) if (sheet.canvas && sheet.drawn !== want()) sheet.canvas.removeAttribute("style");
      for (const sheet of near) if (sheet.task) sheet.task.cancel();
      stage.classList.toggle("moves", stage.scrollWidth > stage.clientWidth || stage.scrollHeight > stage.clientHeight);
      tell();
      later(140);
    },
  };
  // In a long PDF a later page may be wider than all before it.
  (async () => {
    for (const sheet of sheets.slice(40)) {
      await read(sheet);
      if (sheet.wide <= widest) continue;
      widest = sheet.wide;
      if (view === shown && fitted) refit();
    }
  })().catch(error => console.error(error));
  return shown;
}

/** Why a file could not be shown, in the person's words. */
function trouble(file, error) {
  console.error(error);
  if (error?.name === "PasswordException") return ["This PDF is locked", "It opens with a password. Open it again to type one."];
  if (file.type === "application/pdf") return ["This PDF cannot be shown", "Preview could not read it. It may be damaged, or not a PDF at all."];
  return ["This picture cannot be shown", "Preview could not read it. It may be damaged, or of a kind this computer does not show."];
}

async function open() {
  let file;
  try { file = await files.opened(); } catch (error) { return say("This file cannot be shown", error.message); }
  if (!file) return say("Preview", "Choose an image or PDF to view here.", true);
  document.title = file.name;
  try {
    view = await (file.type === "application/pdf" ? pdf(file) : picture(file));
  } catch (error) { return say(...trouble(file, error)); }
  if (file.size) info += " · " + (file.size < 1048576
    ? `${Math.ceil(file.size / 1024)} KB` : `${(file.size / 1048576).toFixed(1)} MB`);
  tools.hidden = false;
  refit();
  stage.focus({ preventScroll: true });
}

document.querySelector("#open").addEventListener("click", pick);
// Control and O opens another file, whatever shows.
window.addEventListener("keydown", event => {
  if (!event.ctrlKey || event.altKey || event.metaKey || event.shiftKey || event.key.toLowerCase() !== "o") return;
  event.preventDefault();
  if (!document.querySelector("dialog[open]")) pick();
}, true);
document.querySelector("#in").addEventListener("click", () => zoom(step(size, 1)));
document.querySelector("#out").addEventListener("click", () => zoom(step(size, -1)));
fitButton.addEventListener("click", () => fitted ? zoom(1) : refit());

// The window belongs to WebKit. Follow its actual state, including Escape.
async function toggleFullscreen() {
  try {
    if (document.fullscreenElement) await document.exitFullscreen();
    else await document.documentElement.requestFullscreen();
  } catch {
    note("Could not switch full screen. Try Super+F.");
  }
}
fullscreen.addEventListener("click", toggleFullscreen);
document.addEventListener("fullscreenchange", () => {
  const active = Boolean(document.fullscreenElement);
  fullscreen.ariaLabel = active ? "Exit full screen" : "Enter full screen";
  fullscreen.title = active ? "Exit full screen (Esc)" : "Enter full screen (F11)";
  fullscreen.querySelector("clbr-icon").setAttribute("name", active ? "minimize" : "maximize");
  refit();
});
// After a press with the pointer the keys go on moving what shows: the arrows, Page Down, Space.
tools.addEventListener("click", event => {
  if (event.detail && !event.target.closest("#page")) stage.focus({ preventScroll: true });
});

// The tile changed size: what fits it follows.
let fitting = 0;
new ResizeObserver(() => {
  if (view && !fitted) view.tell?.();
  if (!view || !fitted) return;
  fitting ||= requestAnimationFrame(() => { fitting = 0; if (view && fitted) refit(); });
}).observe(stage);

window.addEventListener("keydown", event => {
  if (!view || event.target === place || event.altKey || event.metaKey || document.querySelector("dialog[open]")) return;
  if (event.key === "F11" && !fullscreen.hidden && !event.ctrlKey && !event.shiftKey) {
    event.preventDefault();
    if (!event.repeat) toggleFullscreen();
    return;
  }
  const does = { "+": () => zoom(step(size, 1)), "=": () => zoom(step(size, 1)), "-": () => zoom(step(size, -1)), "0": refit, "1": () => zoom(1) }[event.key];
  if (!does) return;
  event.preventDefault();
  does();
});

// Control and the wheel zoom about the pointer. The wheel alone scrolls.
stage.addEventListener("wheel", event => {
  if (!view || !event.ctrlKey) return;
  event.preventDefault();
  const turn = event.deltaMode === 1 ? event.deltaY * 40 : event.deltaY;
  zoom(turned(size, Math.exp(-turn * 0.0015)), { x: event.clientX, y: event.clientY });
}, { passive: false });

stage.addEventListener("dblclick", event => {
  if (!view) return;
  if (fitted) zoom(1, { x: event.clientX, y: event.clientY }); else refit();
});

// A press and a pull moves what is larger than the tile.
let pulled = null;
stage.addEventListener("pointerdown", event => {
  if (!view || event.button !== 0 || event.pointerType !== "mouse" || !stage.classList.contains("moves")) return;
  pulled = { x: event.clientX, y: event.clientY, left: stage.scrollLeft, top: stage.scrollTop };
  stage.setPointerCapture(event.pointerId);
  stage.classList.add("pulled");
});
stage.addEventListener("pointermove", event => {
  if (!pulled) return;
  stage.scrollLeft = pulled.left - (event.clientX - pulled.x);
  stage.scrollTop = pulled.top - (event.clientY - pulled.y);
});
for (const end of ["pointerup", "pointercancel", "lostpointercapture"]) {
  stage.addEventListener(end, () => { pulled = null; stage.classList.remove("pulled"); });
}

open();
