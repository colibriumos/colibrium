// Wi-Fi: the networks in range, and joining one. The same panel is the
// popup under the item in the bar and, with the saved networks under it,
// the tile. The desktop does the joining and keeps the passwords. This page
// is told names and strengths, never a saved password.
import { bar, watch, wifi } from "/desktop.js";
import { ask, note } from "/kit.js";
import { LitElement, html, nothing, svg } from "/lit.js";
import { bars, joinable, short, standing, status } from "./wifi.js";

const strength = level => html`
  <svg slot="start" class="bars" viewBox="0 0 16 16" aria-hidden="true">
    ${[0, 1, 2, 3].map(bar => svg`<rect x=${1 + bar * 4} y=${11 - bar * 3} width="2.4" height=${4 + bar * 3} rx=".8" class=${bar < level ? "lit" : ""}/>`)}
  </svg>`;
const locked = html`
  <svg class="lock" viewBox="0 0 16 16" role="img" aria-label="Needs a password">
    <rect x="3.5" y="7.2" width="9" height="6.3" rx="1.4"/><path d="M5.6 7.2V5.4a2.4 2.4 0 0 1 4.8 0v1.8"/>
  </svg>`;

class Panel extends LitElement {
  static properties = {
    saved: { type: Boolean },
    now: { state: true }, read: { state: true }, busy: { state: true },
    asking: { state: true }, trouble: { state: true }, stopped: { state: true },
  };
  // The look's own rules style what is inside, so it is drawn in the page itself.
  createRenderRoot() { return this; }

  constructor() {
    super();
    Object.assign(this, { saved: false, now: null, read: false, busy: "", asking: null, trouble: "", stopped: "" });
  }

  connectedCallback() {
    super.connectedCallback();
    this.listen();
    // The desktop keeps a popup's page for a while after it closes. Each
    // time it shows, the networks are looked for again.
    this.seen = () => {
      if (document.hidden) return void (this.asking = null);
      if (this.stopped) this.listen();
      wifi.scan().catch(() => {});
    };
    document.addEventListener("visibilitychange", this.seen);
    wifi.scan().catch(() => {});
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    document.removeEventListener("visibilitychange", this.seen);
    this.end?.();
  }

  listen() {
    this.stopped = "";
    this.end = watch("wifi", now => {
      this.now = now;
      this.read = true;
      bar.set(short(now)).catch(() => {});
    }, error => {
      // The person turned the access off, and the desktop has told them so.
      this.stopped = error.message;
      bar.set("").catch(() => {});
    });
  }

  /** Does one change, and says why if the desktop would not. */
  async change(doing) {
    this.trouble = "";
    try {
      await doing();
      return true;
    } catch (error) {
      this.trouble = error.message;
      return false;
    }
  }

  async join(network, password) {
    if (this.busy) return;
    this.trouble = "";
    this.busy = network.name;
    try {
      await wifi.join(network.name, password);
      this.asking = null;
      note(`On ${network.name}`);
    } catch (error) {
      // The desktop says when the person has to give the password, or give it again.
      if (error.name === "PasswordError") this.asking = { network, message: error.message };
      else this.trouble = error.message;
    } finally {
      this.busy = "";
    }
  }

  pressed(name) {
    const network = this.now?.networks.find(network => network.name === name);
    if (!network || network.joined || network.joining || !joinable(network)) return;
    if (network.security === "password" && !network.known) this.asking = { network, message: "" };
    else this.join(network);
  }

  typed(event) {
    event.preventDefault();
    this.join(this.asking.network, new FormData(event.target).get("password"));
  }

  async forget(name) {
    const used = this.now?.name === name;
    const text = `Its password is forgotten too.${used ? " This computer leaves it now." : ""}`;
    if (!await ask({ title: `Forget ${name}?`, text, act: "Forget", danger: true })) return;
    if (await this.change(() => wifi.forget(name))) note(`Forgot ${name}`);
  }

  updated(changed) {
    // The password is typed as soon as it is asked for.
    if (changed.has("asking") && this.asking) this.querySelector('input[name="password"]')?.focus();
  }

  key() {
    const { network, message } = this.asking;
    const joining = this.busy === network.name;
    return html`
      <form class="key" @submit=${this.typed}>
        <h2>${network.name}</h2>
        <p role=${message ? "alert" : nothing}>${message || "This network needs a password."}</p>
        <label>Password
          <input name="password" type=${this.shown ? "text" : "password"} required maxlength="64" autocomplete="off" spellcheck="false" ?disabled=${joining}>
        </label>
        <label class="show"><input type="checkbox" .checked=${Boolean(this.shown)}
          @change=${event => { this.shown = event.target.checked; this.requestUpdate(); }}> Show the password</label>
        <div class="answers">
          <button type="button" ?disabled=${joining} @click=${() => { this.asking = null; }}>Cancel</button>
          <button class="primary" ?disabled=${joining}>${joining ? "Joining…" : "Join"}</button>
        </div>
      </form>`;
  }

  networks(now) {
    if (!now.on) return nothing;
    if (!now.networks.length) return html`<clbr-empty label="Looking for networks" detail="None heard yet."></clbr-empty>`;
    return html`
      <clbr-list act label="Networks" @act=${event => this.pressed(event.detail.value)}>
        ${now.networks.map(network => {
          const [state, tone] = standing(network, this.busy);
          return html`
            <clbr-row label=${network.name} detail=${network.joined ? state : nothing} value=${network.name} state=${network.joined ? nothing : state} tone=${tone}
              ?selected=${network.joined} ?disabled=${!joinable(network)}>
              ${strength(bars(network.strength))}
              ${network.security === "password" && !network.known ? locked : nothing}
              ${network.joined ? html`<button class="plain" @click=${() => this.change(() => wifi.leave())}>Leave</button>` : nothing}
            </clbr-row>`;
        })}
      </clbr-list>`;
  }

  kept(now) {
    if (!this.saved || !now.known.length) return nothing;
    return html`
      <clbr-list label="Saved networks">
        ${now.known.map(name => html`
          <clbr-row label=${name} detail=${now.name === name && now.state === "joined" ? "In use" : nothing}>
            <button class="plain" @click=${() => this.forget(name)}>Forget</button>
          </clbr-row>`)}
      </clbr-list>`;
  }

  render() {
    if (this.stopped) return html`<clbr-empty label="Wi-Fi is not shown" detail=${this.stopped}></clbr-empty>`;
    if (!this.read) return nothing;
    const now = this.now;
    if (!now) return html`<clbr-empty label="No Wi-Fi" detail="This computer has no Wi-Fi card that the desktop can use."></clbr-empty>`;
    return html`
      <div class="clbr-summary">
        <clbr-list>
          <clbr-row label="Wi-Fi" detail=${status(now)}>
            <span class="clbr-symbol" slot="start" aria-hidden="true"><clbr-icon name="wifi"></clbr-icon></span>
            <input type="checkbox" role="switch" .checked=${now.on} ?disabled=${now.blocked}
              @change=${event => this.change(() => wifi.set(event.target.checked)).then(done => { if (!done) event.target.checked = now.on; })}>
          </clbr-row>
        </clbr-list>
      </div>
      ${this.trouble ? html`<p class="trouble" role="alert">${this.trouble}</p>` : nothing}
      ${this.asking ? this.key() : this.networks(now)}
      ${this.asking ? nothing : this.kept(now)}`;
  }
}
customElements.define("wifi-panel", Panel);
