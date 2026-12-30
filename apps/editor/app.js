// Editor: opens a file of text and writes back what the person changed.
// Opened by itself it holds a text that is not saved anywhere yet.
//
// The desktop hands this page one file: its name and an address to read
// it from. The page cannot name a file or look into a folder, and saving
// writes that same file and no other. Another file, or a place for a new
// one, is picked by the person in the desktop's own window, which the
// page asks for and never sees. The text is edited with Monaco,
// the editor of VS Code, which comes with the app (see monaco/). Only its
// colouring of text is used. The parts that check a language as it is
// typed run in workers of their own and are not shipped.
import { closeWindow, files, unsaved } from "/desktop.js";
import { ask, note } from "/kit.js";
import * as json from "./json.js";
import { parse, theme } from "./look.js";
import { language, marked, prose, short } from "./names.js";

const stage = document.querySelector("#stage");
const bar = document.querySelector("#bar");
const state = document.querySelector("#state");
const keep = document.querySelector("#save");
const other = document.querySelector("#open");
const copy = document.querySelector("#as");
const wrap = document.querySelector("#wrap");
const make = (tag, set = {}, ...inside) => {
  const made = Object.assign(document.createElement(tag), set);
  made.append(...inside);
  return made;
};

// The parts of Monaco 0.58.0 this app loads, by the names its files have:
// the editor, what it can do (find, fold, the list of commands), and the
// colouring of each language, fetched when a file of it is opened.
const PARTS = ["vs/editor-CG9c2pE-", "vs/toggleHighContrast-CmI6H2gJ", "vs/basic-languages/monaco.contribution"];
const HOME = new URL("./monaco/", import.meta.url);

/** Monaco, loaded when a file is opened. */
function library() {
  // The one worker it starts finds links and words behind the text. It is
  // made out of a file of this app: the page's rules allow no other.
  globalThis.MonacoEnvironment = {
    getWorker: (_, label) => new Worker(new URL("vs/assets/editor.worker-Dpo8bqBT.js", HOME), { name: label }),
  };
  const load = globalThis.require;
  load.config({ paths: { vs: new URL("vs", HOME).pathname } });
  return new Promise((loaded, failed) => load(PARTS, monaco => {
    monaco.languages.register(json.about);
    monaco.languages.setMonarchTokensProvider(json.about.id, json.language);
    monaco.languages.setLanguageConfiguration(json.about.id, json.conf);
    loaded(monaco);
  }, failed));
}

/** A sentence in place of the text: nothing is open, or why the file cannot be shown. */
function say(label, detail) {
  bar.hidden = true;
  stage.className = "says";
  const pick = make("button", { className: "primary", type: "button", textContent: "Open a file" });
  pick.addEventListener("click", another);
  stage.replaceChildren(make("clbr-empty", { label, detail }, pick));
  pick.focus({ preventScroll: true });
}

/**
 * The person picks another file, in the desktop's own window. It takes
 * the place of the one this tile held, and the page starts again with it.
 * Gives whether one was picked. A file that cannot be shown is said, and
 * the tile holds what it held.
 */
async function another() {
  let next;
  try { next = await files.pick(); } catch (error) {
    if (await ask({ title: "This file cannot be shown", text: error.message, act: "Pick another", cancel: "Close" })) return another();
    return false;
  }
  if (next) location.reload();
  return Boolean(next);
}

/**
 * One of the look's colours as [red, green, blue, alpha]. A colour the
 * page writes in a way `parse` does not read is painted and read back.
 */
const probe = document.body.appendChild(make("i", { hidden: true }));
function tone(name) {
  probe.style.color = `var(--${name})`;
  const computed = getComputedStyle(probe).color;
  const read = parse(computed);
  if (read) return read;
  const paint = make("canvas", { width: 1, height: 1 }).getContext("2d", { willReadFrequently: true });
  paint.fillStyle = computed;
  paint.fillRect(0, 0, 1, 1);
  const [red, green, blue, alpha] = paint.getImageData(0, 0, 1, 1).data;
  return [red / 255, green / 255, blue / 255, alpha / 255];
}

/** The letters the text is set in: the look's own, for figures and code. */
function letters() {
  const root = getComputedStyle(document.documentElement);
  return { fontFamily: root.getPropertyValue("--figures").trim() || "monospace", fontSize: Math.round(parseFloat(root.fontSize) * 0.8) };
}

/** Takes the editor's colours and letters from the look as it is now. */
function dress(monaco, editor) {
  const tones = Object.fromEntries(["ink", "quiet", "ground", "accent", "good", "warn", "danger", "glint"].map(name => [name, tone(name)]));
  monaco.editor.defineTheme("colibrium", theme(tones));
  monaco.editor.setTheme("colibrium");
  editor?.updateOptions(letters());
}

/** The question a tile asks before its changes go, as it closes or opens another file: "save", "drop", or null to stay. */
function leaving(name, lost = "close") {
  const answer = (text, value, set = {}) => make("button", { textContent: text, value, type: "button", ...set });
  const answers = [answer("Cancel", ""), answer("Don't save", "drop", { className: "danger" }), answer("Save", "save", { className: "primary", autofocus: true })];
  const dialog = make("dialog", { className: "clbr-ask" },
    make("form", { method: "dialog" },
      make("h2", { textContent: `Save the changes to ${short(name, 30)}?` }),
      make("p", { textContent: `They are lost if you ${lost} without saving.` }),
      make("div", { className: "answers" }, ...answers)));
  for (const each of answers) each.addEventListener("click", () => dialog.close(each.value));
  document.body.append(dialog);
  dialog.returnValue = "";
  dialog.showModal();
  return new Promise(resolve => dialog.addEventListener("close", () => {
    resolve(dialog.returnValue || null);
    setTimeout(() => dialog.remove(), 400);
  }, { once: true }));
}

/**
 * The menu's Paste asks the page for what was copied, and a page is only
 * given what it copied itself. The key is the person's own act and pastes
 * anything, so the menu says so in place of doing nothing.
 */
function paste() {
  const board = navigator.clipboard;
  const read = board?.readText?.bind(board);
  if (!read) return;
  board.readText = async () => {
    const text = await read().catch(() => "");
    if (!text) note("Press Control and V to paste what was copied in another program");
    return text;
  };
}

async function open() {
  const began = performance.now(), took = [];
  const lap = name => took.push(`${name} ${Math.round(performance.now() - began)}`);
  let file;
  try { file = await files.opened(); } catch (error) { return say("This file cannot be shown", error.message); }
  // Opened by itself, it holds a text that has no file yet.
  const named = () => file?.name ?? "Untitled";
  const edits = () => file ? file.edits : true;
  document.title = named();
  lap("asked");

  const waits = setTimeout(() => { stage.className = "says"; stage.replaceChildren(make("p", { className: "waits", textContent: "Opening…" })); }, 400);
  let monaco, text, mark;
  try {
    const [answer, loaded] = await Promise.all([file ? fetch(file.address) : null, library()]);
    if (answer && !answer.ok) throw new Error(`reading it gave ${answer.status}`);
    const bytes = new Uint8Array(answer ? await answer.arrayBuffer() : 0);
    // The mark some programs put before the text is kept for the saving, and is not shown.
    mark = marked(bytes);
    text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
    monaco = loaded;
  } catch (error) {
    console.error(error);
    return say("This file cannot be shown", "Editor could not read it as text.");
  } finally { clearTimeout(waits); }
  lap("loaded");

  const first = text => text.slice(0, text.search(/\r?\n|$/));
  const model = monaco.editor.createModel(text, language(named(), first(text)) ?? undefined, monaco.Uri.file(`/${named()}`));
  const reads = prose(model.getLanguageId());
  const set = letters();
  // The letters are fetched before the first line is measured with them.
  await document.fonts.load(`${set.fontSize}px ${set.fontFamily}`).catch(() => {});
  lap("letters");
  dress(monaco);
  paste();
  stage.className = "text";
  stage.replaceChildren();
  // What floats over the text is put on the page itself, so that no part of the frame cuts it.
  const floats = document.body.appendChild(make("div", { className: "monaco-editor floats" }));
  const motion = !matchMedia("(prefers-reduced-motion: reduce)").matches;
  const editor = monaco.editor.create(stage, {
    placeholder: !file ? "Start typing…" : undefined,
    model, theme: "colibrium", ...set, lineHeight: 1.6, fontLigatures: false,
    readOnly: !edits(), domReadOnly: !edits(), automaticLayout: true,
    wordWrap: reads ? "on" : "off", wrappingIndent: "same",
    quickSuggestions: !reads, wordBasedSuggestions: reads ? "off" : "currentDocument",
    minimap: { enabled: false }, stickyScroll: { enabled: false }, glyphMargin: false, lineNumbersMinChars: 4,
    padding: { top: 3, bottom: 14 }, scrollBeyondLastLine: false, smoothScrolling: motion,
    cursorBlinking: "blink", cursorSmoothCaretAnimation: motion ? "on" : "off", renderLineHighlight: "line",
    overviewRulerLanes: 0, overviewRulerBorder: false, hideCursorInOverviewRuler: true,
    scrollbar: { verticalScrollbarSize: 11, horizontalScrollbarSize: 11, useShadows: false },
    bracketPairColorization: { enabled: false }, guides: { indentation: true },
    // A page of an app opens no web address, so a link in the text is only text.
    links: false, colorDecorators: false, mouseWheelZoom: true,
    fixedOverflowWidgets: true, overflowWidgetsDomNode: floats, useShadowDOM: false,
  });
  document.fonts.ready.then(() => monaco.editor.remeasureFonts());
  // For someone at the log: when the page's script began, and how long each step took after that, in milliseconds.
  requestAnimationFrame(() => { lap("drawn"); console.debug(`Editor opened ${file?.size ?? 0} bytes: began at ${Math.round(began)}, then ${took.join(", ")}`); });

  // The look changed: the desktop swaps its stylesheet, and the text follows.
  let dressing = 0;
  new MutationObserver(() => { clearTimeout(dressing); dressing = setTimeout(() => dress(monaco, editor), 60); })
    .observe(document.head, { childList: true });

  // What is on disk is what the text was when it was last read or saved.
  let kept = model.getAlternativeVersionId(), changed = false, saving = null;
  const tell = () => {
    const now = model.getAlternativeVersionId() !== kept;
    keep.disabled = !now;
    if (!edits()) return;
    document.title = `${now ? "• " : ""}${named()}`;
    if (now === changed) return;
    state.textContent = now ? "Unsaved" : file ? "Saved" : "New file";
    changed = now;
    unsaved(now).catch(error => console.error(error));
  };

  /** Writes the text to the file. Gives whether it is saved now. */
  async function write(over) {
    const version = model.getAlternativeVersionId();
    try {
      await files.save((mark ? "\ufeff" : "") + model.getValue(), { over });
    } catch (error) {
      if (error.name === "InvalidStateError") {
        const replace = await ask({
          title: `${short(file.name, 30)} was changed by something else`,
          text: "Saving puts what is here in its place, and that change is lost.", act: "Replace it", danger: true,
        });
        return replace ? write(true) : false;
      }
      console.error(error);
      const again = await ask({ title: "The file was not saved", text: error.message, act: "Try again", cancel: "Close" });
      return again ? write(over) : false;
    }
    kept = version;
    tell();
    note("Saved");
    return true;
  }

  /** Saves the text as a new file, where the person says. Gives whether it is saved now. */
  async function writeAs() {
    const version = model.getAlternativeVersionId();
    let made;
    try {
      made = await files.saveAs((mark ? "\ufeff" : "") + model.getValue(), { name: named() });
    } catch (error) {
      console.error(error);
      const again = await ask({ title: "The file was not saved", text: error.message, act: "Try again", cancel: "Close" });
      return again ? writeAs() : false;
    }
    if (!made) return false;
    // The tile holds the new file from here on.
    file = made;
    kept = version;
    monaco.editor.setModelLanguage(model, language(file.name, first(model.getValue())) ?? "plaintext");
    const reads = prose(model.getLanguageId());
    editor.updateOptions({ readOnly: false, domReadOnly: false, placeholder: undefined });
    setWrap(reads);
    held();
    tell();
    note("Saved");
    return true;
  }
  const once = how => saving ??= how().finally(() => { saving = null; editor.focus(); });
  const save = () => {
    if (!edits() || !changed) return Promise.resolve(!changed);
    return once(() => file ? write(false) : writeAs());
  };
  const saveAs = () => once(writeAs);

  // The editor and its button share the same wrap setting, including after Save as.
  function setWrap(on) {
    editor.updateOptions({ wordWrap: on ? "on" : "off" });
    wrap.ariaPressed = String(on);
  }
  wrap.ariaPressed = String(reads);
  wrap.onclick = () => { setWrap(wrap.ariaPressed !== "true"); editor.focus(); };
  editor.addCommand(monaco.KeyMod.Alt | monaco.KeyCode.KeyZ, () => wrap.click());
  document.querySelector("#find").onclick = () => {
    editor.focus();
    editor.trigger("toolbar", "actions.find", null);
  };

  /** Refresh file details when opening or saving under another name. */
  function held() {
    keep.hidden = !edits();
    const description = edits() ? named() : named() + " · Read only";
    editor.updateOptions({ ariaLabel: description });
    copy.title = description + " · Save as (Ctrl+Shift+S)";
    keep.title = named() + " · Save (Ctrl+S)";
    state.textContent = !edits() ? "Read only" : changed ? "Unsaved" : file ? "Saved" : "New file";
    copy.ariaLabel = edits() ? "Save as" : "Read only. Save a copy";
  }
  held();
  model.onDidChangeContent(tell);
  keep.addEventListener("click", save);
  copy.addEventListener("click", saveAs);

  // Another file takes this one's place, once the changes here are saved or let go.
  let picking = false;
  async function pick() {
    if (picking || asking || saving) return;
    picking = true;
    try {
      if (changed) {
        const answer = await leaving(named(), "open another file");
        if (!answer || (answer === "save" && !await save())) return;
      }
      // The page starts again with the file, so nothing here is asked about twice.
      const dropped = changed;
      if (dropped) await unsaved(false);
      if (!await another() && dropped) await unsaved(true);
    } finally { picking = false; editor.focus(); }
  }
  other.addEventListener("click", pick);
  bar.hidden = false;

  // Control and S saves from anywhere in the tile, with Shift under another name, and Control and O
  // opens another file. Control with plus, minus and zero sizes the letters.
  window.addEventListener("keydown", event => {
    const key = event.key.toLowerCase();
    if (!event.ctrlKey || event.altKey || event.metaKey || (key !== "s" && key !== "o")) return;
    event.preventDefault();
    if (document.querySelector("dialog[open]")) return;
    if (key === "o") pick(); else if (event.shiftKey) saveAs(); else save();
  }, true);
  const sizes = { fontZoomIn: monaco.KeyCode.Equal, fontZoomOut: monaco.KeyCode.Minus, fontZoomReset: monaco.KeyCode.Digit0 };
  for (const [does, key] of Object.entries(sizes)) {
    editor.addCommand(monaco.KeyMod.CtrlCmd | key, () => editor.trigger("keyboard", `editor.action.${does}`, null));
  }

  // The tile is closing with changes in it. The desktop asks once: with
  // no answer here, closing it again closes it.
  let asking = false;
  window.addEventListener("leave", async () => {
    if (asking) return;
    if (!changed) return closeWindow();
    asking = true;
    try {
      const answer = await leaving(named());
      if (answer === "save" && await save()) return closeWindow();
      if (answer === "drop") { await unsaved(false); return closeWindow(); }
      // Staying: the next close asks again.
      await unsaved(changed);
      editor.focus();
    } finally { asking = false; }
  });

  editor.focus();
}

open();
