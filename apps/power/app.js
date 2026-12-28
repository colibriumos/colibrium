// The app's own page: what the computer does by itself when nobody is
// there, and whether it is kept awake for now. The same four values stand
// behind the cup in the bar, so each shows what the other changed.
import { awake, watch } from "/desktop.js";
// The kit draws the rows.
import "/kit.js";
import { LitElement, html, nothing } from "/lit.js";
import { TIMES, after, offered } from "./power.js";

class Rest extends LitElement {
  static properties = { now: { state: true }, trouble: { state: true } };
  // The look's own rules style what is inside, so it is drawn in the page itself.
  createRenderRoot() { return this; }

  constructor() {
    super();
    Object.assign(this, { now: null, trouble: "" });
  }

  connectedCallback() {
    super.connectedCallback();
    this.listen();
    // If the person turned the access back on since, it works again when they come back.
    this.seen = () => { if (this.stopped && !document.hidden) this.listen(); };
    document.addEventListener("visibilitychange", this.seen);
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    document.removeEventListener("visibilitychange", this.seen);
    this.end?.();
  }

  listen() {
    this.stopped = false;
    this.end = watch("awake", now => { this.now = now; this.trouble = ""; },
      error => { this.stopped = true; this.now = null; this.trouble = error.message; });
  }

  // The desktop says why when it will not make a change, and so does this page.
  // What shows goes back to what holds.
  set(change) {
    this.trouble = "";
    awake.set(change).catch(error => { this.trouble = error.message; this.requestUpdate(); });
  }

  render() {
    const trouble = this.trouble ? html`<p class="trouble" role="alert">${this.trouble}</p>` : nothing;
    if (!this.now) return trouble;
    const { on } = this.now;
    return html`
      <clbr-list label="When nobody is there">
        ${TIMES.map(time => html`
          <clbr-row label=${time.label} ?disabled=${on}>
            <select .value=${String(this.now[time.name])} @change=${event => this.set({ [time.name]: Number(event.target.value) })}>
              ${offered(time, this.now[time.name]).map(seconds => html`
                <option value=${seconds} ?selected=${seconds === this.now[time.name]}>${after(seconds)}</option>`)}
            </select>
          </clbr-row>`)}
        <clbr-row label="Keep awake" detail="Nothing above happens until this is turned off or you log out. The cup in the bar does the same.">
          <input type="checkbox" role="switch" .checked=${on} @change=${event => this.set({ on: event.target.checked })}>
        </clbr-row>
      </clbr-list>${trouble}`;
  }
}
customElements.define("power-rest", Rest);
