// Shortcuts: every keyboard shortcut in one list, in groups. A press on a
// shortcut's keys reads other keys for it, and a form adds a shortcut that
// opens an app. The desktop holds the shortcuts. This page says which keys
// were pressed and which app to open, never a command.
import { apps, keys, watch } from "/desktop.js";
import { ask, note } from "/kit.js";
import { LitElement, html, nothing } from "/lit.js";
import { found, grouped, hint, standing } from "./shortcuts.js";

// Each picture is written whole, so its lines are drawn as a picture's and not as the page's.
const back = html`
  <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" stroke-width="1.5"
    stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.6 8a5.4 5.4 0 1 0 1.7-3.9"></path><path d="M2.6 2.4v3.2h3.2"></path></svg>`;
const cross = html`
  <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" stroke-width="1.5"
    stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 4l8 8M12 4l-8 8"></path></svg>`;

class Panel extends LitElement {
  static properties = {
    all: { state: true }, typed: { state: true }, stopped: { state: true }, trouble: { state: true },
    adding: { state: true }, choices: { state: true }, wanted: { state: true }, app: { state: true },
    // Whose keys are being read: the `keys` of a shortcut in the list, or "new" in the form.
    reading: { state: true },
    // Why the keys just pressed were not taken: { keys, text }, for the same.
    refused: { state: true },
    pressed: { state: true }, named: { state: true },
  };
  // The look's own rules style what is inside, so it is drawn in the page itself.
  createRenderRoot() { return this; }

  constructor() {
    super();
    Object.assign(this, { all: null, typed: "", stopped: "", trouble: "", adding: false, choices: [], wanted: "", app: "",
      reading: null, refused: null, pressed: null, named: null });
  }

  connectedCallback() {
    super.connectedCallback();
    this.end = watch("keys", all => { this.all = all; }, error => { this.stopped = error.message; });
    // The search field and the plus sit in the window's bar, outside this element.
    this.find = document.querySelector("#find");
    this.plus = document.querySelector("#add");
    this.find?.addEventListener("input", () => { this.typed = this.find.value; });
    this.plus?.addEventListener("click", () => this.begin());
    // What each app is called comes with the list. Its picture is asked for here.
    apps.list().then(all => { this.choices = all; }, () => {});
  }

  updated() {
    // The search field and the plus work on the list, and go while the form is open.
    const tools = document.querySelector("#tools");
    if (tools) tools.hidden = this.adding || Boolean(this.stopped);
  }

  /** The picture of an app or a program, as the desktop's list of apps gives it. */
  picture(id, name) {
    const known = this.choices.find(choice => choice.app === id);
    return html`<clbr-mark slot="start" .of=${known ?? { app: id, name }}></clbr-mark>`;
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    this.stop?.abort();
    this.end?.();
  }

  /**
   * Reads the keys the person presses for `whose`, until `take` accepts
   * some or the person stops: Escape, a press elsewhere, ten seconds with
   * no key. `take` rejects with why keys cannot be used, and the next are read.
   */
  async read(whose, take) {
    this.stop?.abort();
    const stop = this.stop = new AbortController();
    Object.assign(this, { reading: whose, refused: null, trouble: "" });
    const away = event => { if (!event.target.closest?.(".reading")) stop.abort(); };
    addEventListener("pointerdown", away, true);
    for (;;) {
      const pressed = await keys.next({ signal: stop.signal });
      if (!pressed) break;
      try {
        await take(pressed);
        this.refused = null;
        break;
      } catch (error) {
        this.refused = { keys: whose, text: error.message };
        // Keys that cannot be a shortcut, or are in use: the person presses others.
        if (!["TypeError", "InvalidStateError"].includes(error.name)) break;
      }
    }
    removeEventListener("pointerdown", away, true);
    if (this.stop === stop) this.reading = null;
  }

  /** A press on a shortcut's keys: the next keys pressed become its keys. */
  change(shortcut) {
    if (this.reading === shortcut.keys) return void this.stop?.abort();
    this.read(shortcut.keys, pressed => keys.set(shortcut.keys, pressed));
  }

  async reset(shortcut) {
    this.stop?.abort();
    try {
      await keys.reset(shortcut.keys);
      this.refused = null;
    } catch (error) {
      this.refused = { keys: shortcut.keys, text: error.message };
    }
  }

  async remove(shortcut) {
    this.stop?.abort();
    if (!await ask({ title: `Remove ${shortcut.keys}?`, text: `It opens ${shortcut.does}.`, act: "Remove", danger: true })) return;
    try {
      await keys.remove(shortcut.keys);
      note(`Removed ${shortcut.keys}`);
    } catch (error) {
      this.trouble = error.message;
    }
  }

  async begin() {
    this.stop?.abort();
    Object.assign(this, { adding: true, trouble: "", wanted: "", app: "", pressed: null, named: null, refused: null });
    try {
      this.choices = await apps.list();
    } catch (error) {
      this.trouble = error.message;
    }
    await this.updateComplete;
    this.querySelector("#which")?.focus();
  }

  cancel() {
    this.stop?.abort();
    this.adding = false;
  }

  /** In the form: the keys pressed are named, with what already uses them. */
  listen() {
    if (this.reading === "new") return void this.stop?.abort();
    this.read("new", async pressed => {
      const named = await keys.name(pressed);
      Object.assign(this, { pressed, named });
    });
  }

  async save() {
    this.trouble = "";
    const opened = this.choices.find(choice => choice.app === this.app);
    try {
      await keys.add(this.pressed, this.app);
      note(`${this.named.keys} opens ${opened?.name ?? this.app}`);
      this.adding = false;
    } catch (error) {
      this.trouble = error.message;
    }
  }

  form() {
    const shown = found(this.choices, this.wanted).slice(0, 60);
    const reading = this.reading === "new", refused = this.refused?.keys === "new" ? this.refused.text : "";
    const state = this.named ? standing(this.named) : null;
    const ready = Boolean(this.app && this.pressed && state?.free);
    return html`
      <section class="new">
        <h2>New shortcut</h2>
        <div class="step">
          <label for="does">What it does</label>
          <select id="does"><option>Open an app</option></select>
        </div>
        <div class="step">
          <label for="which">Which app</label>
          <input id="which" type="search" placeholder="Find an app" autocomplete="off" spellcheck="false" .value=${this.wanted}
            @input=${event => { this.wanted = event.target.value; }}>
          ${shown.length
            ? html`<clbr-list select label="" .value=${this.app} @change=${event => { this.app = event.detail.value; }}>
                ${shown.map(choice => html`
                  <clbr-row label=${choice.name} detail=${choice.about || nothing} value=${choice.app}>
                    ${this.picture(choice.app, choice.name)}
                  </clbr-row>`)}
              </clbr-list>`
            : html`<p class="said taken">No app is called that.</p>`}
        </div>
        <div class="step">
          <span class="label" id="keys-label">Keys</span>
          <button type="button" class="combo press ${reading ? "reading" : this.named ? "named" : ""}" aria-labelledby="keys-label" @click=${() => this.listen()}>
            ${reading ? "Press the keys now" : this.named ? this.named.keys : "Press here, then press the keys"}
          </button>
          <p class="said ${refused || state && !state.free ? "taken" : state ? "free" : ""}" role="status">${refused || state?.text
            || "Hold Super, or Ctrl and Alt, and press a key."}</p>
        </div>
        ${this.trouble ? html`<p class="trouble" role="alert">${this.trouble}</p>` : nothing}
        <div class="answers">
          <button type="button" @click=${() => this.cancel()}>Cancel</button>
          <button type="button" class="primary" ?disabled=${!ready} @click=${() => this.save()}>Add</button>
        </div>
      </section>`;
  }

  /** One shortcut: what it does, or the app it opens, and its keys in one box that a press changes. */
  row(shortcut) {
    const reading = this.reading === shortcut.keys;
    const refused = this.refused?.keys === shortcut.keys ? this.refused.text : "";
    return html`
      <clbr-row label=${shortcut.does}>
        ${shortcut.app ? this.picture(shortcut.app, shortcut.does) : nothing}
        ${shortcut.was ? html`
          <button type="button" class="plain small" title=${`Back to ${shortcut.was}`} aria-label=${`Back to ${shortcut.was}`}
            @click=${() => this.reset(shortcut)}>${back}</button>` : nothing}
        ${shortcut.yours ? html`
          <button type="button" class="plain small" title="Remove" aria-label=${`Remove ${shortcut.keys}`}
            @click=${() => this.remove(shortcut)}>${cross}</button>` : nothing}
        <button type="button" class="combo ${reading ? "reading" : ""} ${shortcut.was ? "changed" : ""}" ?disabled=${shortcut.fixed}
          title=${hint(shortcut)} aria-label=${`${shortcut.keys}. ${hint(shortcut)}`}
          @click=${() => this.change(shortcut)}>${reading ? "Press keys…" : shortcut.keys}</button>
      </clbr-row>
      ${refused ? html`<p class="said taken under" role="alert">${refused}</p>` : nothing}`;
  }

  list() {
    const groups = grouped(this.all, this.typed);
    if (!groups.length) return html`<clbr-empty label="No shortcut matches" detail="Try fewer letters, or the name of a key."></clbr-empty>`;
    return groups.map(({ group, rows }) => rows.length
      ? html`<clbr-list label=${group}>${rows.map(shortcut => this.row(shortcut))}</clbr-list>`
      : html`<clbr-list label=${group}><clbr-row label="None yet" detail="Press + to add one that opens an app."></clbr-row></clbr-list>`);
  }

  render() {
    if (this.stopped) return html`<clbr-empty label="Shortcuts are not shown" detail=${this.stopped}></clbr-empty>`;
    if (!this.all) return nothing;
    if (this.adding) return this.form();
    return html`${this.trouble ? html`<p class="trouble" role="alert">${this.trouble}</p>` : nothing}${this.list()}`;
  }
}
customElements.define("shortcuts-panel", Panel);
