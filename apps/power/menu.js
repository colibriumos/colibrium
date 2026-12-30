// The five choices, as rows. The popup under the item in the bar shows
// them, and so does the app's own page. A choice that closes programs is
// asked once more in its own row before it is done.
import { closeWindow, power, watch } from "/desktop.js";
// The kit draws the rows and the icons.
import "/kit.js";
import { LitElement, html, nothing } from "/lit.js";
import { CHOICES, press, words } from "./power.js";

class Menu extends LitElement {
  static properties = {
    // Set on the popup: it goes once the screen is locked.
    closes: { type: Boolean },
    // A word over the rows, where the page has other rows too.
    label: {},
    asked: { state: true }, busy: { state: true }, trouble: { state: true },
  };
  // The look's own rules style what is inside, so it is drawn in the page itself.
  createRenderRoot() { return this; }

  constructor() {
    super();
    Object.assign(this, { closes: false, asked: "", busy: "", trouble: "" });
  }

  connectedCallback() {
    super.connectedCallback();
    // The desktop keeps the popup between two presses. Each opening starts
    // with nothing asked, and so does coming back to the app's page.
    const fresh = () => Object.assign(this, { asked: "", trouble: "" });
    this.ends = [watch("bar.pressed", fresh, () => {})];
    this.seen = () => { if (document.hidden) fresh(); };
    document.addEventListener("visibilitychange", this.seen);
    // With no row picked yet, the arrows start at the first or the last.
    // Escape takes a question back before it closes anything.
    this.keys = event => {
      if (event.key === "Escape" && this.asked) { event.stopPropagation(); return fresh(); }
      if (document.activeElement?.localName === "clbr-row") return;
      const rows = [...this.querySelectorAll("clbr-row")];
      ({ ArrowDown: rows[0], ArrowUp: rows.at(-1) })[event.key]?.focus();
    };
    document.addEventListener("keydown", this.keys, true);
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    document.removeEventListener("keydown", this.keys, true);
    document.removeEventListener("visibilitychange", this.seen);
    for (const end of this.ends) end?.();
  }

  async pick(value) {
    if (this.busy) return;
    const next = press(value, this.asked);
    this.trouble = "";
    if (next.ask) return void (this.asked = next.ask);
    if (!next.do) return;
    this.busy = next.do;
    try {
      await power.do(next.do);
      this.asked = "";
      if (this.closes && next.do === "lock") await closeWindow();
    } catch (error) {
      // The menu stays, and says why nothing happened.
      this.trouble = error.message;
    } finally {
      this.busy = "";
    }
  }

  render() {
    return html`
      <clbr-list act label=${this.label ?? nothing} @act=${event => this.pick(event.detail.value)}>
        ${CHOICES.map(choice => {
          const { label, detail } = words(choice, this.asked);
          return html`
            <clbr-row label=${label} detail=${detail ?? nothing} .value=${choice.value}
              ?data-confirm=${Boolean(choice.sure)} ?data-asked=${this.asked === choice.value} ?disabled=${Boolean(this.busy) && this.busy !== choice.value}>
              <clbr-icon slot="start" name=${choice.icon}></clbr-icon>
            </clbr-row>`;
        })}
      </clbr-list>
      ${this.trouble ? html`<p class="trouble" role="alert">${this.trouble}</p>` : nothing}`;
  }
}
customElements.define("power-menu", Menu);
