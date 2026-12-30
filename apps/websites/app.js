// Websites: makes an app out of a website. The person types an address,
// the desktop looks the site up for its name and picture, and on their
// word it becomes an app with a window and a sign-in of its own. The list
// shows the ones already made, to open or to remove.
//
// This page gives the desktop an address and a name. The desktop does the
// looking and the writing, and only for this app.
import { sites } from "/desktop.js";
import { ask, note } from "/kit.js";
import { LitElement, html, nothing } from "/lit.js";

class Panel extends LitElement {
  static properties = {
    filter: { state: true }, all: { state: true }, stopped: { state: true }, trouble: { state: true },
    // The address being looked up, and what was found there: { address, host, name, picture, also }.
    looking: { state: true }, found: { state: true }, name: { state: true }, adding: { state: true },
  };
  // The look's own rules style what is inside, so it is drawn in the page itself.
  createRenderRoot() { return this; }

  constructor() {
    super();
    Object.assign(this, { filter: "", all: null, stopped: "", trouble: "", looking: "", found: null, name: "", adding: false });
  }

  connectedCallback() {
    super.connectedCallback();
    // The address and its button sit in the header, outside this element.
    this.address = document.querySelector("#address");
    this.button = document.querySelector("#add");
    document.querySelector("#tools")?.addEventListener("submit", event => { event.preventDefault(); this.look(); });
    this.address?.addEventListener("input", () => { this.trouble = ""; });
    this.addEventListener("keydown", event => {
      if (event.key === "Escape" && this.found && !this.adding) this.cancel();
    });
    this.read();
  }

  async read() {
    try {
      this.all = await sites.list();
      if (this.all.length < 5) this.filter = "";
    } catch (error) { this.stopped = error.message; }
  }

  updated() {
    // The address row is for asking. It goes while what was found waits for an answer.
    const tools = document.querySelector("#tools");
    if (tools) tools.hidden = Boolean(this.found) || Boolean(this.stopped);
    if (this.button) this.button.disabled = Boolean(this.looking) || !this.all;
    if (this.address) this.address.disabled = Boolean(this.looking);
  }

  /** Has the desktop look the typed address up. What it finds is shown before anything is made. */
  async look() {
    const typed = this.address.value.trim();
    if (this.looking || !this.all || this.found) return;
    if (!typed) {
      this.trouble = "Enter a website address.";
      this.address.focus();
      return;
    }
    Object.assign(this, { looking: typed, trouble: "", found: null });
    try {
      const found = await sites.look(typed);
      Object.assign(this, { found, name: found.name });
      await this.updateComplete;
      this.querySelector("#name")?.select();
    } catch (error) {
      this.trouble = error.message;
      this.looking = "";
      await this.updateComplete;
      this.address.focus();
    } finally {
      this.looking = "";
    }
  }

  async cancel() {
    this.trouble = "";
    this.found = null;
    await this.updateComplete;
    this.address.focus();
  }

  async add() {
    const name = this.name.trim();
    if (!name || this.adding) return;
    Object.assign(this, { adding: true, trouble: "" });
    try {
      await sites.add(this.found.address, name);
      note(`${name} is an app now. Find it in the launcher.`);
      this.found = null;
      this.address.value = "";
      this.filter = "";
      await this.read();
      this.address.focus();
    } catch (error) {
      this.trouble = error.message;
    } finally {
      this.adding = false;
    }
  }

  async open(site) {
    try { await sites.open(site.app); } catch (error) { this.trouble = error.message; }
  }

  async remove(site) {
    const sure = await ask({
      title: `Remove ${site.name}?`,
      text: `The app goes, and so does the sign-in ${site.host} kept on this computer. The website itself is not changed.`,
      act: "Remove", danger: true,
    });
    if (!sure) return;
    try {
      await sites.remove(site.app);
      note(`Removed ${site.name}`);
    } catch (error) {
      this.trouble = error.message;
    }
    await this.read();
  }

  /** What was looked up: its picture, a name to change, and where it leads. */
  form() {
    const { host, picture, also } = this.found;
    return html`
      <form class="new" aria-label="Confirm website" @submit=${event => { event.preventDefault(); this.add(); }}>
        <div class="what">
          <span class="picture">${picture ? html`<img src=${picture} alt="">` : html`<clbr-icon name="globe"></clbr-icon>`}</span>
          <div class="named">
            <label for="name">App name</label>
            <input id="name" type="text" maxlength="40" autocomplete="off" spellcheck="false" required .value=${this.name}
              @input=${event => { this.name = event.target.value; }}>
          </div>
        </div>
        <p class="where">Opens <b>${host}</b> in its own window.
          ${also.length ? html`Pages of ${also.join(" and ")} stay in that window too.` : nothing}
          Other links open in your browser.</p>
        <div class="answers">
          <button type="button" class="plain" ?disabled=${this.adding} @click=${() => this.cancel()}>Cancel</button>
          <button class="primary" ?disabled=${this.adding || !this.name.trim()}><clbr-icon name="plus"></clbr-icon>${this.adding ? "Adding…" : "Add app"}</button>
        </div>
      </form>`;
  }

  row(site) {
    const host = site.host ?? site.address;
    return html`
      <div class="row" role="listitem">
        <button class="open" title=${`Open ${site.name} · ${host}`} aria-label=${`Open ${site.name} at ${host}`}
          @click=${() => this.open(site)}>
          <clbr-mark .of=${site}></clbr-mark>
          <span class="words"><strong>${site.name}</strong><small>${host}</small></span>
          <clbr-icon name="arrow-up-right"></clbr-icon>
        </button>
        <button class="plain remove" title=${`Remove ${site.name}`} aria-label=${`Remove ${site.name}`}
          @click=${() => this.remove(site)}><clbr-icon name="trash-2"></clbr-icon></button>
      </div>`;
  }

  library() {
    if (!this.all.length) return this.found || this.looking ? nothing : html`
      <div class="empty"><p>Websites you add will appear here and in the launcher.</p></div>`;
    const term = this.filter.trim().toLowerCase();
    const list = this.all.filter(site => `${site.name} ${site.host ?? site.address}`.toLowerCase().includes(term));
    return html`
      <div class="library">
        <h2>Your apps</h2><span class="count" aria-live="polite">${list.length}</span>
        ${this.all.length < 5 ? nothing : html`
          <clbr-search>
            <clbr-icon name="search"></clbr-icon>
            <input type="search" aria-label="Filter apps" placeholder="Filter apps" .value=${this.filter}
              @input=${event => { this.filter = event.target.value; }}>
          </clbr-search>`}
      </div>
      ${list.length ? html`<div class="sites" role="list">${list.map(site => this.row(site))}</div>`
        : html`<div class="empty" role="status">No apps match your search.</div>`}`;
  }

  render() {
    if (this.stopped) return html`<clbr-empty label="Websites are not shown" detail=${this.stopped}></clbr-empty>`;
    if (!this.all) return nothing;
    return html`
      ${this.looking ? html`<p class="said" role="status"><clbr-icon name="loader-circle"></clbr-icon>Checking website…</p>` : nothing}
      ${this.trouble ? html`<p class="trouble" role="alert">${this.trouble}</p>` : nothing}
      ${this.found ? this.form() : nothing}
      ${this.library()}`;
  }
}
customElements.define("websites-panel", Panel);
