// The menu of a program's item in the bar: what can be done with that one
// program. The desktop says which item was pressed, and does what is
// picked. This page is told names, never a process.
import { apps, closeWindow, programs, watch } from "/desktop.js";
// The kit draws the rows.
import "/kit.js";
import { LitElement, html, nothing } from "/lit.js";
import { choices } from "./running.js";

class Menu extends LitElement {
  static properties = { start: { state: true }, list: { state: true }, trouble: { state: true } };
  // The look's own rules style what is inside, so it is drawn in the page itself.
  createRenderRoot() { return this; }

  constructor() {
    super();
    Object.assign(this, { start: "", list: [], trouble: "" });
  }

  connectedCallback() {
    super.connectedCallback();
    // The desktop keeps this page between two presses, so each is a new start.
    const said = error => { this.trouble = error.message; };
    this.ends = [
      watch("bar.pressed", ({ start = "" }) => { this.start = start; this.trouble = ""; }, said),
      watch("programs.running", list => { this.list = list; }, said),
    ];
    // With no entry picked yet, the arrows start at the first or the last.
    this.keys = event => {
      if (document.activeElement?.localName === "clbr-row") return;
      const rows = [...this.querySelectorAll("clbr-row")];
      ({ ArrowDown: rows[0], ArrowUp: rows.at(-1) })[event.key]?.focus();
    };
    document.addEventListener("keydown", this.keys);
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    document.removeEventListener("keydown", this.keys);
    for (const end of this.ends) end?.();
  }

  get entry() { return this.list.find(each => each.start === this.start); }

  async pick(choice) {
    const entry = this.entry;
    if (!entry) return;
    this.trouble = "";
    try {
      if (choice === "open") await apps.open(entry.program);
      if (choice === "quit") await programs.quit(entry.start);
      await closeWindow();
    } catch (error) {
      // The menu stays, and says why nothing happened.
      this.trouble = error.message;
    }
  }

  render() {
    const trouble = this.trouble ? html`<p class="trouble" role="alert">${this.trouble}</p>` : nothing;
    const entry = this.entry;
    if (!entry) return trouble;
    return html`
      <clbr-list act label=${entry.name} @act=${event => this.pick(event.detail.value)}>
        ${choices(entry).map(({ value, label }) => html`<clbr-row label=${label} .value=${value}>
          <clbr-icon slot="start" name=${value === "open" ? "arrow-up-right" : "x"}></clbr-icon>
        </clbr-row>`)}
      </clbr-list>${trouble}`;
  }
}
customElements.define("running-menu", Menu);
