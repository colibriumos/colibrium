// Running: every program the desktop started that is still there, and
// closing one. The desktop knows what runs and closes it. This page is
// told names, never a process. A program with no window also has an item
// in the bar, whose menu is in menu.js.
import { apps, programs, watch } from "/desktop.js";
import { note } from "/kit.js";
import { LitElement, html, nothing } from "/lit.js";
import { detail, split } from "./running.js";

class Panel extends LitElement {
  static properties = {
    list: { state: true }, closing: { state: true }, trouble: { state: true }, stopped: { state: true },
  };
  // The look's own rules style what is inside, so it is drawn in the page itself.
  createRenderRoot() { return this; }

  constructor() {
    super();
    Object.assign(this, { list: null, closing: new Set(), trouble: "", stopped: "" });
  }

  connectedCallback() {
    super.connectedCallback();
    this.listen();
    // If the person turned the access off and on while the tile was away, it listens again.
    this.seen = () => { if (!document.hidden && this.stopped) this.listen(); };
    document.addEventListener("visibilitychange", this.seen);
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    document.removeEventListener("visibilitychange", this.seen);
    this.end?.();
  }

  listen() {
    this.stopped = "";
    this.end = watch("programs.running", list => {
      this.list = list;
      this.closing = new Set([...this.closing].filter(start => list.some(each => each.start === start)));
    }, error => {
      // The person turned the access off, and the desktop has told them so.
      this.stopped = error.message;
    });
  }

  /** Starts the program again. One that is running shows its window instead. */
  async show(entry) {
    this.trouble = "";
    try {
      await apps.open(entry.program);
    } catch (error) {
      this.trouble = error.message;
    }
  }

  async quit(entry) {
    this.trouble = "";
    this.closing = new Set([...this.closing, entry.start]);
    try {
      await programs.quit(entry.start);
      note(`Closing ${entry.name}`);
    } catch (error) {
      this.closing = new Set([...this.closing].filter(start => start !== entry.start));
      this.trouble = error.message;
    }
  }

  row(entry) {
    const closing = this.closing.has(entry.start);
    // A program that is no longer installed has no picture to ask for.
    const picture = entry.program
      ? html`<img slot="start" class="picture" src=${apps.icon(entry.program)} alt="">`
      : nothing;
    return html`
      <clbr-row label=${entry.name} detail=${detail(entry) || nothing} state=${closing ? "Closing" : nothing} ?disabled=${closing}>
        ${picture}
        ${entry.background && entry.program ? html`<button class="plain" @click=${() => this.show(entry)}>Open</button>` : nothing}
        <button class="plain" @click=${() => this.quit(entry)}>Quit</button>
      </clbr-row>`;
  }

  render() {
    if (this.stopped) return html`<clbr-empty label="Running programs are not shown" detail=${this.stopped}></clbr-empty>`;
    if (!this.list) return nothing;
    const { hidden, shown } = split(this.list);
    const none = html`<clbr-empty label="Nothing in the background"
      detail="A program that keeps running after its window is closed shows here, and in the bar."></clbr-empty>`;
    return html`
      ${hidden.length ? html`<clbr-list label="No window">${hidden.map(each => this.row(each))}</clbr-list>` : none}
      ${this.trouble ? html`<p class="trouble" role="alert">${this.trouble}</p>` : nothing}
      ${shown.length ? html`<clbr-list label="With a window">${shown.map(each => this.row(each))}</clbr-list>` : nothing}`;
  }
}
customElements.define("running-panel", Panel);
