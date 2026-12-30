// Bluetooth: the person's devices, the ones nearby, and pairing one. The
// same panel is the popup under the item in the bar and, with Forget, the
// tile. The desktop does the pairing and keeps the keys. This page is told
// names and kinds, never a device's address.
import { bluetooth, watch } from "/desktop.js";
import { ask, note } from "/kit.js";
import { LitElement, html, nothing, svg } from "/lit.js";
import { detail, question, spaced, split, standing, status } from "./bluetooth.js";

const drawn = {
  audio: svg`<path d="M3 10.5V8a5 5 0 0 1 10 0v2.5"/><rect x="2.2" y="9.6" width="2.6" height="4.2" rx="1"/><rect x="11.2" y="9.6" width="2.6" height="4.2" rx="1"/>`,
  keyboard: svg`<rect x="1.5" y="4.2" width="13" height="7.6" rx="1.4"/><path d="M4.2 7h.01M6.7 7h.01M9.3 7h.01M11.8 7h.01M5 9.5h6"/>`,
  mouse: svg`<rect x="4.6" y="1.8" width="6.8" height="12.4" rx="3.4"/><path d="M8 4.4v2.2"/>`,
  gamepad: svg`<path d="M4.6 5h6.8a3.1 3.1 0 0 1 3 2.4l.5 2.5a1.6 1.6 0 0 1-2.8 1.3L11 10H5l-1.1 1.2a1.6 1.6 0 0 1-2.8-1.3l.5-2.5A3.1 3.1 0 0 1 4.6 5z"/>`,
  phone: svg`<rect x="4.4" y="1.6" width="7.2" height="12.8" rx="1.6"/><path d="M7.2 12.1h1.6"/>`,
  computer: svg`<rect x="2.6" y="3" width="10.8" height="7.2" rx="1"/><path d="M1.4 12.8h13.2"/>`,
  screen: svg`<rect x="1.8" y="2.6" width="12.4" height="8.2" rx="1"/><path d="M5.6 13.4h4.8M8 10.8v2.6"/>`,
  printer: svg`<path d="M4.4 5.8V2.4h7.2v3.4"/><rect x="1.8" y="5.8" width="12.4" height="5.4" rx="1"/><path d="M4.4 9.4h7.2v4.2H4.4z"/>`,
  other: svg`<path d="M4.6 5l6.6 6-3.3 3V2l3.3 3-6.6 6"/>`,
};
const picture = kind => html`
  <svg slot="start" class="kind" viewBox="0 0 16 16" aria-hidden="true">${drawn[kind] ?? drawn.other}</svg>`;

class Panel extends LitElement {
  static properties = {
    manage: { type: Boolean },
    now: { state: true }, read: { state: true }, busy: { state: true },
    trouble: { state: true }, stopped: { state: true },
  };
  // The look's own rules style what is inside, so it is drawn in the page itself.
  createRenderRoot() { return this; }

  constructor() {
    super();
    Object.assign(this, { manage: false, now: null, read: false, busy: "", trouble: "", stopped: "" });
  }

  connectedCallback() {
    super.connectedCallback();
    this.listen();
    // The desktop keeps a popup's page for a while after it closes. Each
    // time it shows, devices are searched for again.
    this.seen = () => {
      if (document.hidden) return;
      if (this.stopped) this.listen();
      this.search();
    };
    document.addEventListener("visibilitychange", this.seen);
    this.search();
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    document.removeEventListener("visibilitychange", this.seen);
    this.end?.();
  }

  listen() {
    this.stopped = "";
    this.end = watch("bluetooth", now => {
      this.now = now;
      this.read = true;
    }, error => {
      // The person turned the access off, and the desktop has told them so.
      this.stopped = error.message;
    });
  }

  /** Looks for devices. Off, there is nothing to look with, and that is no trouble. */
  search() { return bluetooth.search().catch(() => {}); }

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

  async connect(device) {
    if (this.busy) return;
    this.trouble = "";
    this.busy = device.id;
    try {
      await bluetooth.connect(device.id);
      note(`${device.name} is connected`);
    } catch (error) {
      this.trouble = error.message;
    } finally {
      this.busy = "";
    }
  }

  pressed(id) {
    const device = this.now?.devices.find(device => device.id === id);
    if (device && !device.connected) this.connect(device);
  }

  async forget(device) {
    const text = "To use it again it has to be paired again.";
    if (!await ask({ title: `Forget ${device.name}?`, text, act: "Forget", danger: true })) return;
    if (await this.change(() => bluetooth.forget(device.id))) note(`Forgot ${device.name}`);
  }

  async power(event, now) {
    const on = event.target.checked;
    if (!await this.change(() => bluetooth.set(on))) event.target.checked = now.on;
    else if (on) setTimeout(() => this.search(), 1500);
  }

  code(pairing) {
    const asked = question(pairing);
    const answer = yes => this.change(() => bluetooth.answer(yes));
    return html`
      <section class="code" aria-live="polite">
        <h2>Pairing ${pairing.name}</h2>
        <p>${asked.text}</p>
        <output aria-label="The code">${spaced(pairing.code)}</output>
        <div class="answers">
          <button @click=${() => answer(false)}>${asked.no}</button>
          ${asked.yes ? html`<button class="primary" @click=${() => answer(true)}>${asked.yes}</button>` : nothing}
        </div>
      </section>`;
  }

  row(device) {
    return html`
      <clbr-row label=${device.name} detail=${detail(device) || nothing} value=${device.id} state=${standing(device, this.busy)}
        ?selected=${device.connected} ?disabled=${Boolean(this.busy) && this.busy !== device.id}>
        ${picture(device.kind)}
        ${device.connected ? html`<button class="plain" @click=${() => this.change(() => bluetooth.disconnect(device.id))}>Disconnect</button>` : nothing}
        ${this.manage && device.paired && !this.busy ? html`<button class="plain" @click=${() => this.forget(device)}>Forget</button>` : nothing}
      </clbr-row>`;
  }

  devices(now) {
    if (!now.on) return nothing;
    const { mine, nearby } = split(now.devices);
    const act = event => this.pressed(event.detail.value);
    return html`
      ${mine.length ? html`<clbr-list act label="My devices" @act=${act}>${mine.map(device => this.row(device))}</clbr-list>` : nothing}
      ${nearby.length
        ? html`<clbr-list act label=${now.searching ? "Nearby, still searching" : "Nearby"} @act=${act}>${nearby.map(device => this.row(device))}</clbr-list>`
        : html`<clbr-empty label=${now.searching ? "Searching for devices" : "No other devices nearby"}
            detail="Put the device in pairing mode so that it can be found."></clbr-empty>`}
      ${now.searching ? nothing : html`<p class="search"><button class="plain" @click=${() => this.search()}><clbr-icon name="refresh-cw"></clbr-icon> Search again</button></p>`}`;
  }

  render() {
    if (this.stopped) return html`<clbr-empty label="Bluetooth is not shown" detail=${this.stopped}></clbr-empty>`;
    if (!this.read) return nothing;
    const now = this.now;
    if (!now) return html`<clbr-empty label="No Bluetooth" detail="This computer has no Bluetooth that the desktop can use."></clbr-empty>`;
    return html`
      <div class="clbr-summary">
        <clbr-list>
          <clbr-row label="Bluetooth" detail=${status(now)}>
            <span class="clbr-symbol" slot="start" aria-hidden="true"><clbr-icon name="bluetooth"></clbr-icon></span>
            <input type="checkbox" role="switch" .checked=${now.on} ?disabled=${now.blocked} @change=${event => this.power(event, now)}>
          </clbr-row>
        </clbr-list>
      </div>
      ${this.trouble ? html`<p class="trouble" role="alert">${this.trouble}</p>` : nothing}
      ${now.pairing ? this.code(now.pairing) : this.devices(now)}`;
  }
}
customElements.define("bluetooth-panel", Panel);
