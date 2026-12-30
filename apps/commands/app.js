// Commands: makes an app out of a terminal command. The person types a
// command, the desktop finds the program's name and picture, and on their
// word it becomes an app: a window with a terminal that runs the command.
// The list shows the ones already made, to open or to remove.
//
// This page gives the desktop a command and a name. The desktop does the
// looking and the writing, and only for this app.
import { commands } from "/desktop.js";
import { ask, note } from "/kit.js";
import { LitElement, html, nothing } from "/lit.js";

class Panel extends LitElement {
  static properties = {
    all: { state: true }, stopped: { state: true }, trouble: { state: true },
    // Whether a command is being looked at, and what was found: { command, name, program, picture, glyph }.
    looking: { state: true }, found: { state: true }, name: { state: true }, adding: { state: true },
  };
  // The look's own rules style what is inside, so it is drawn in the page itself.
  createRenderRoot() { return this; }

  constructor() {
    super();
    Object.assign(this, { all: null, stopped: "", trouble: "", looking: false, found: null, name: "", adding: false });
  }

  connectedCallback() {
    super.connectedCallback();
    // The command and its button sit in the window's bar, outside this element.
    this.command = document.querySelector("#command");
    this.button = document.querySelector("#add");
    document.querySelector("#tools")?.addEventListener("submit", event => { event.preventDefault(); this.look(); });
    this.command?.addEventListener("input", () => { this.trouble = ""; });
    this.read();
  }

  async read() {
    try { this.all = await commands.list(); } catch (error) { this.stopped = error.message; }
  }

  updated() {
    // The command row is for asking. It goes while what was found waits for an answer.
    const tools = document.querySelector("#tools");
    if (tools) tools.hidden = Boolean(this.found) || Boolean(this.stopped);
    if (this.button) this.button.disabled = this.looking || !this.all;
    if (this.command) this.command.disabled = this.looking;
  }

  /** Has the desktop look at the typed command. What it finds is shown before anything is made. */
  async look() {
    const typed = this.command.value.trim();
    if (!typed || this.looking) return;
    Object.assign(this, { looking: true, trouble: "", found: null });
    try {
      const found = await commands.look(typed);
      Object.assign(this, { found, name: found.name });
      await this.updateComplete;
      this.querySelector("#name")?.select();
    } catch (error) {
      this.trouble = error.message;
      await this.updateComplete;
      this.command.focus();
    } finally {
      this.looking = false;
    }
  }

  async cancel() {
    this.found = null;
    await this.updateComplete;
    this.command.focus();
  }

  async add() {
    const name = this.name.trim();
    if (!name || this.adding) return;
    Object.assign(this, { adding: true, trouble: "" });
    try {
      await commands.add(this.found.command, name);
      note(`${name} is an app now. Find it in the launcher.`);
      this.found = null;
      this.command.value = "";
      await this.read();
      this.command.focus();
    } catch (error) {
      this.trouble = error.message;
    } finally {
      this.adding = false;
    }
  }

  async open(made) {
    try { await commands.open(made.app); } catch (error) { this.trouble = error.message; }
  }

  async remove(made) {
    const sure = await ask({
      title: `Remove ${made.name}?`,
      text: "The app goes, and what it runs now is ended. The program itself stays installed.",
      act: "Remove", danger: true,
    });
    if (!sure) return;
    try {
      await commands.remove(made.app);
      note(`Removed ${made.name}`);
    } catch (error) {
      this.trouble = error.message;
    }
    await this.read();
  }

  /** What was looked at: its picture, a name to change, and the command in full. */
  form() {
    const { command, picture, glyph } = this.found;
    return html`
      <form class="new" @submit=${event => { event.preventDefault(); this.add(); }}>
        <div class="what">
          <span class="picture">${picture ? html`<img src=${picture} alt="">` : html`<clbr-icon name=${glyph}></clbr-icon>`}</span>
          <div class="named">
            <label for="name">Name</label>
            <input id="name" type="text" maxlength="40" autocomplete="off" spellcheck="false" required .value=${this.name}
              @input=${event => { this.name = event.target.value; }}>
          </div>
        </div>
        <p class="runs" aria-label="The command">${command}</p>
        <p class="where">Runs this in a window of its own, the way your terminal does: with your files, the network, and your password if it asks for one.</p>
        <div class="answers">
          <button type="button" @click=${() => this.cancel()}>Cancel</button>
          <button class="primary" ?disabled=${this.adding || !this.name.trim()}>Add ${this.name.trim() || "command"}</button>
        </div>
      </form>`;
  }

  row(made) {
    return html`
      <clbr-row label=${made.name} detail=${made.command}>
        <clbr-mark slot="start" .of=${made}></clbr-mark>
        <button type="button" class="plain small" title="Remove" aria-label=${`Remove ${made.name}`}
          @click=${() => this.remove(made)}><clbr-icon name="trash-2"></clbr-icon></button>
        <button type="button" @click=${() => this.open(made)}>Open</button>
      </clbr-row>`;
  }

  render() {
    if (this.stopped) return html`<clbr-empty label="Commands are not shown" detail=${this.stopped}></clbr-empty>`;
    if (!this.all) return nothing;
    return html`
      ${this.looking ? html`<p class="said" role="status">Looking for the program…</p>` : nothing}
      ${this.trouble ? html`<p class="trouble" role="alert">${this.trouble}</p>` : nothing}
      ${this.found ? this.form() : nothing}
      ${this.all.length
        ? html`<clbr-list label="Your commands">${this.all.map(made => this.row(made))}</clbr-list>`
        : this.found || this.looking ? nothing : html`<clbr-empty label="No commands yet"
            detail="Type a terminal command above. It becomes an app: in the launcher, in a window of its own with a terminal that runs it."></clbr-empty>`}`;
  }
}
customElements.define("commands-panel", Panel);
