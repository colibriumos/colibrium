// The desktop's elements: the parts of an app that plain HTML does not have.
// Load them once and write them as tags, in any framework or in none:
//
//   <script type="module" src="/kit.js"></script>
//   <clbr-app name="Network">
//     <clbr-page name="Wi-Fi">
//       <clbr-list label="Known networks" select>
//         <clbr-row label="Home" detail="Secured" state="Connected" value="home"></clbr-row>
//       </clbr-list>
//     </clbr-page>
//   </clbr-app>
//
// Two small ones go anywhere, in a row or beside a word:
//
//   <clbr-icon name="wifi"></clbr-icon>     one of the desktop's icons
//   <clbr-mark></clbr-mark>                 the picture of an app: mark.of = app
//
// Buttons, fields, switches, sliders and progress stay plain HTML, styled by
// /desktop.css. Each element here draws its own frame and leaves what is put
// inside it to the app, so a framework can render into it freely. They take
// the theme's variables, and a `part` names each piece an app may restyle:
//   clbr-app::part(bar) { ... }
import { LitElement, html, css, nothing } from "/lit.js";

const base = css`
  *, ::before, ::after { box-sizing: border-box; }
  [hidden] { display: none !important; }
  button {
    font: inherit; color: inherit; border: 0; background: none; border-radius: var(--round); cursor: default;
    transition: background var(--quick), color var(--quick);
  }
  :focus-visible { outline: 2px solid var(--focus-ring); outline-offset: 2px; }
  h1, h2, h3, p { margin: 0; font-weight: var(--strong); }
  @media (prefers-reduced-motion: reduce) { * { transition-duration: 0s !important; } }
`;

const tell = (from, name, detail) => from.dispatchEvent(new CustomEvent(name, { detail, bubbles: true, composed: true }));

/**
 * The frame of an app: its pages down the side, a bar with the page's name,
 * and the page itself, which alone scrolls. In a narrow tile the pages move
 * to a row along the top. With one page or none there is no side.
 *
 * `name` is the app's. `page` is the name of the page that shows, and
 * setting it turns to that page. What is put in slot="bar" sits at the right
 * of the bar: a choice, a button. What is put in slot="tools" is a row
 * above the content, which starts and ends where the content does and
 * stays while it scrolls: a search field and what goes with it. In a
 * see-through tile the whole frame is glass. It fires `change` with
 * { page } when the person turns the page.
 */
class App extends LitElement {
  static properties = { name: {}, page: { reflect: true }, pages: { state: true } };
  static styles = [base, css`
    :host { display: block; height: 100%; min-width: 0; min-height: 0; container-type: inline-size; }
    .frame { height: 100%; display: grid; grid-template: "side bar" auto "side tools" auto "side main" minmax(0, 1fr) / auto minmax(0, 1fr); }
    nav { grid-area: side; width: 12rem; overflow: auto; display: flex; flex-direction: column; gap: .15rem; padding: .6rem; }
    nav h1 { margin: .35rem .7rem .8rem; font-size: .76rem; color: var(--quiet); white-space: nowrap; }
    nav button { text-align: left; color: var(--quiet); padding: .32rem .7rem; white-space: nowrap; }
    nav button:hover { background: var(--fill); color: var(--ink); }
    nav button[aria-current] { background: var(--selected); color: var(--ink); }
    header {
      grid-area: bar; min-height: 3rem; padding: 0 .75rem 0 1.5rem; background: var(--content, var(--ground));
      display: flex; align-items: center; justify-content: space-between; gap: 1rem;
    }
    header h1 { font-size: 1rem; white-space: nowrap; }
    header slot { display: flex; align-items: center; justify-content: flex-end; gap: .6rem; flex: 1; min-width: 0; }
    /* What works on the content, such as a search field: a row as wide as the content, which stays while it scrolls. */
    .tools { grid-area: tools; min-width: 0; padding: 0 1.5rem; background: var(--content, var(--ground)); }
    ::slotted([slot="tools"]) { display: flex; align-items: stretch; gap: .6rem; margin: 0 0 .6rem; }
    main { grid-area: main; overflow: auto; overscroll-behavior: none; padding: .5rem 1.5rem 1.3rem; background: var(--content, var(--ground)); }
    /* The frame's inner edge: one thin line between the side and the content. */
    .sided :is(header, .tools, main) { box-shadow: -1px 0 0 var(--line); }
    @container (max-width: 44rem) {
      .frame { grid-template: "side" auto "bar" auto "tools" auto "main" minmax(0, 1fr) / minmax(0, 1fr); }
      nav { width: auto; flex-direction: row; align-items: center; padding: .5rem .6rem; scrollbar-width: thin; }
      nav h1 { margin: 0 .9rem 0 .5rem; }
      .sided :is(header, .tools, main) { box-shadow: none; }
      .sided header { box-shadow: 0 -1px 0 var(--line); }
      header { padding-left: 1.1rem; }
      main, .tools { padding-inline: 1.1rem; }
    }
  `];

  constructor() {
    super();
    this.pages = [];
  }

  /** The pages put inside, read again whenever they change. */
  read() {
    this.pages = [...this.children].filter(child => child.localName === "clbr-page");
  }

  get current() {
    return this.pages.find(page => page.name === this.page) ?? this.pages[0];
  }

  turn(page) {
    if (page === this.current) return;
    this.page = page.name;
    tell(this, "change", { page: page.name });
  }

  /** The arrows move through the pages, as in a list. */
  keys(event) {
    const step = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[event.key];
    const next = this.pages[this.pages.indexOf(this.current) + step];
    if (!step || !next) return;
    event.preventDefault();
    this.turn(next);
    this.updateComplete.then(() => this.renderRoot.querySelector("nav [aria-current]")?.focus());
  }

  updated() {
    const current = this.current;
    for (const page of this.pages) page.toggleAttribute("active", page === current);
    if (current === this.shown) return;
    this.shown = current;
    const main = this.renderRoot.querySelector("main");
    if (main) main.scrollTop = 0;
    // Along the top of a narrow tile, the row of pages follows the one that shows.
    this.renderRoot.querySelector("nav [aria-current]")?.scrollIntoView({ block: "nearest", inline: "nearest" });
    // A page hears when it comes into view, to start what it shows.
    current?.dispatchEvent(new CustomEvent("show"));
  }

  render() {
    const current = this.current, sided = this.pages.length > 1;
    return html`
      <div class="frame ${sided ? "sided" : ""}">
        ${sided ? html`
          <nav part="side" aria-label=${this.name || "Pages"} @keydown=${this.keys}>
            ${this.name ? html`<h1>${this.name}</h1>` : nothing}
            ${this.pages.map(page => html`
              <button type="button" aria-current=${page === current ? "page" : nothing}
                tabindex=${page === current ? 0 : -1} @click=${() => this.turn(page)}>${page.name}</button>`)}
          </nav>` : nothing}
        <header part="bar"><h1>${current?.name ?? this.name ?? ""}</h1><slot name="bar"></slot></header>
        <div class="tools" part="tools"><slot name="tools"></slot></div>
        <main part="content"><slot @slotchange=${this.read}></slot></main>
      </div>`;
  }
}

/**
 * One page of an app. `name` is what the side calls it. It fires `show`
 * each time it comes into view.
 */
class Page extends HTMLElement {
  static observedAttributes = ["name"];
  get name() { return this.getAttribute("name") ?? ""; }
  set name(name) { this.setAttribute("name", name); }
  attributeChangedCallback() { this.closest("clbr-app")?.read?.(); }
}

/**
 * Rows drawn as one group, under a `label` if it has one. With `select` the
 * person picks one row: a press or the arrows choose it, `value` is its
 * value, and the list fires `change` with { value }. With `act` each row is
 * something to do: a press, Enter or Space on a row fires `act` with
 * { value }, and the arrows only move from row to row. There the app marks
 * a row itself, with `selected`.
 */
class List extends LitElement {
  static properties = { label: {}, select: { type: Boolean, reflect: true }, act: { type: Boolean, reflect: true }, value: {} };
  static styles = [base, css`
    :host { display: block; margin: 0 0 1.5rem; }
    h3 { margin: 0 1rem .45rem; font-size: .78rem; color: var(--quiet); }
    .group { background: var(--raised); border-radius: var(--round-large); padding: 0 1rem; box-shadow: inset 0 0 0 var(--edge) var(--edge-ink); }
    :host(:is([select], [act])) .group { padding: .25rem; }
  `];

  constructor() {
    super();
    this.select = false;
    this.act = false;
  }

  get rows() {
    return [...this.children].filter(child => child.localName === "clbr-row");
  }

  /** Tells each row whether it can be pressed and whether it is picked. */
  mark() {
    const rows = this.rows, pressed = this.select || this.act;
    const enabled = rows.filter(row => !row.disabled && !row.hidden);
    const held = enabled.find(row => row.tabIndex === 0);
    const selected = enabled.find(row => row.value === this.value);
    const reachable = (this.select ? selected : held) ?? enabled[0];
    for (const row of rows) {
      row.choosable = pressed;
      if (this.select) row.selected = this.value != null && row.value === this.value;
      else if (!this.act) row.selected = false;
      if (pressed) row.tabIndex = row === reachable ? 0 : -1; else row.removeAttribute("tabindex");
      row.setAttribute("role", this.select ? "option" : this.act ? "button" : "listitem");
      if (this.select) row.setAttribute("aria-selected", row.selected); else row.removeAttribute("aria-selected");
    }
  }

  pick(row) {
    if (!row || row.disabled || row.hidden) return;
    if (this.act) return void tell(this, "act", { value: row.value });
    if (row.value === this.value) return;
    this.value = row.value;
    tell(this, "change", { value: row.value });
  }

  /** The row an event came from, unless it came from a control in that row. */
  rowOf(event) {
    const path = event.composedPath();
    const row = path.find(node => node.localName === "clbr-row");
    const control = row && path.slice(0, path.indexOf(row)).some(node => node.matches?.("button, input, select, textarea, a"));
    return control ? null : row;
  }

  pressed(event) {
    if (this.select || this.act) this.pick(this.rowOf(event));
  }

  keys(event) {
    if (!this.select && !this.act) return;
    const from = this.rowOf(event);
    const rows = this.rows.filter(row => !row.disabled && !row.hidden);
    const at = rows.indexOf(from);
    if (at < 0) return;
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      return this.pick(from);
    }
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: rows.length - 1 }[event.key];
    if (to === undefined || !rows[to]) return;
    event.preventDefault();
    if (this.select) this.pick(rows[to]);
    else for (const row of this.rows) row.tabIndex = row === rows[to] ? 0 : -1;
    rows[to].focus();
  }

  updated() { this.mark(); }

  render() {
    return html`
      ${this.label ? html`<h3 part="label">${this.label}</h3>` : nothing}
      <div class="group" part="group" role=${this.select ? "listbox" : this.act ? "group" : "list"} aria-label=${this.label ?? nothing}
        @click=${this.pressed} @keydown=${this.keys}><slot @slotchange=${this.mark}></slot></div>`;
  }
}

/**
 * One row: `label`, a quieter `detail` under it, and a short `state` such
 * as "Connected", coloured by `tone` (good, warn or bad). What is put
 * inside sits at the right: a switch, a button, a value. slot="start" puts
 * a picture before the words. A press on the words works a lone switch or
 * checkbox, and a control with no name of its own is named by the row.
 */
class Row extends LitElement {
  static properties = {
    label: {}, detail: {}, state: {}, tone: {}, value: {},
    selected: { type: Boolean, reflect: true }, disabled: { type: Boolean, reflect: true },
    choosable: { type: Boolean, reflect: true },
  };
  static styles = [base, css`
    :host { display: block; outline: none; }
    .row { display: flex; align-items: center; gap: .9rem; min-height: 3rem; padding: .45rem 0; }
    :host(:not(:first-child)) .row { border-top: 1px solid var(--line); }
    .words { flex: 1; min-width: 0; display: grid; }
    .label, .detail { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .detail { font-size: var(--text-caption); color: var(--quiet); }
    .state { font-size: .9rem; color: var(--quiet); white-space: nowrap; }
    .state[data-tone="good"] { color: var(--good); }
    .state[data-tone="warn"] { color: var(--warn); }
    .state[data-tone="bad"] { color: var(--danger); }
    .end { display: flex; align-items: center; gap: .6rem; flex: none; max-width: 60%; }
    ::slotted([slot="start"]) { flex: none; }
    :host([disabled]) .row { opacity: var(--disabled); pointer-events: none; }
    :host([choosable]) .row { padding: .45rem .75rem; border-top: 0; border-radius: var(--round); transition: background var(--quick); }
    :host([choosable]:hover) .row { background: var(--fill); }
    :host([selected]) .row, :host([selected]:hover) .row { background: var(--selected); }
    :host(:focus-visible) .row { outline: 2px solid var(--focus-ring); outline-offset: -2px; }
  `];

  constructor() {
    super();
    Object.assign(this, { selected: false, disabled: false, choosable: false });
  }

  /** What was put at the right of the row. */
  controls() {
    const slot = this.renderRoot.querySelector("slot:not([name])");
    return slot ? slot.assignedElements({ flatten: true }) : [];
  }

  /** A control the row holds takes the row's label as its name, unless it has one. */
  name() {
    for (const control of this.controls()) {
      if (!control.matches("input, select, button, textarea, progress, meter")) continue;
      const named = control.hasAttribute("aria-labelledby") || control.labels?.length
        || (control.hasAttribute("aria-label") && !control.dataset.named) || control.textContent.trim();
      if (named || !this.label) continue;
      control.setAttribute("aria-label", this.label);
      control.dataset.named = "row";
    }
  }

  /** A press on the words works the row's one switch or checkbox. */
  worded() {
    const ticks = this.controls().filter(control => control.matches('input:is([type="checkbox"], [type="radio"])'));
    if (ticks.length === 1 && !ticks[0].disabled) ticks[0].click();
  }

  updated(changed) {
    if (changed.has("disabled") || changed.has("value")) {
      const list = this.parentElement;
      if (list instanceof List) {
        // Batch a whole list of changes into one pass.
        list.requestUpdate();
        if (this.disabled && this.matches(":focus-within"))
          list.updateComplete.then(() => list.rows.find(row => row.tabIndex === 0)?.focus());
      }
      this.inert = this.disabled;
      this.ariaDisabled = String(this.disabled);
    }
    this.name();
    // Among rows that act, the marked one is said to be the one in use.
    if (this.getAttribute("role") === "button" && this.selected) this.setAttribute("aria-current", "true");
    else this.removeAttribute("aria-current");
  }

  render() {
    return html`
      <div class="row" part="row">
        <slot name="start"></slot>
        <div class="words" @click=${this.worded}>
          <span class="label" part="label">${this.label}</span>
          ${this.detail ? html`<span class="detail" part="detail">${this.detail}</span>` : nothing}
        </div>
        ${this.state ? html`<span class="state" part="state" data-tone=${this.tone ?? nothing}>${this.state}</span>` : nothing}
        <span class="end"><slot @slotchange=${this.name}></slot></span>
      </div>`;
  }
}

/**
 * A few choices side by side, one of them chosen. The choices are options:
 *   <clbr-choice value="dark" label="Theme">
 *     <option value="dark">Dark</option><option value="light">Light</option>
 *   </clbr-choice>
 * `value` is the chosen one. It fires `change` when the person chooses.
 */
class Choice extends LitElement {
  static properties = { value: { reflect: true }, label: {}, options: { state: true } };
  static styles = [base, css`
    :host { display: inline-flex; }
    .choice { display: inline-flex; gap: .15rem; padding: .15rem; border-radius: calc(var(--round) + .15rem); background: var(--fill); }
    button { color: var(--quiet); padding: .12rem .8rem; white-space: nowrap; }
    button:hover { color: var(--ink); }
    button[aria-pressed="true"] { background: var(--fill-bright); color: var(--ink); }
    button:disabled { opacity: var(--disabled); color: var(--quiet); }
  `];

  constructor() {
    super();
    this.options = [];
    this.watching = new MutationObserver(() => this.read());
  }

  connectedCallback() {
    super.connectedCallback();
    this.watching.observe(this, { childList: true, subtree: true, characterData: true, attributes: true, attributeFilter: ["value", "disabled"] });
    this.read();
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    this.watching.disconnect();
  }

  read() {
    this.options = [...this.querySelectorAll("option")].map(option => ({ value: option.value, text: option.textContent.trim(), disabled: option.disabled }));
  }

  choose(value) {
    if (value === this.value) return;
    this.value = value;
    tell(this, "change", { value });
  }

  keys(event) {
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
    const open = this.options.filter(option => !option.disabled);
    const next = open[open.findIndex(option => option.value === this.value) + step];
    if (!step || !next) return;
    event.preventDefault();
    this.choose(next.value);
    this.updateComplete.then(() => this.renderRoot.querySelector('[aria-pressed="true"]')?.focus());
  }

  render() {
    return html`
      <div class="choice" part="choice" role="group" aria-label=${this.label ?? nothing} @keydown=${this.keys}>
        ${this.options.map(option => html`
          <button type="button" part="option" aria-pressed=${String(option.value === this.value)} ?disabled=${option.disabled}
            @click=${() => this.choose(option.value)}>${option.text}</button>`)}
      </div>`;
  }
}

/**
 * What a page says when it has nothing to show yet: a `label`, a quieter
 * `detail`, and under them whatever is put inside, such as one button.
 */
class Empty extends LitElement {
  static properties = { label: {}, detail: {} };
  static styles = [base, css`
    :host { display: block; padding: 2.2rem .3rem; }
    h2 { font-size: 1.35rem; letter-spacing: -.01em; margin: 0 0 .5rem; }
    p { font-weight: inherit; color: var(--quiet); max-width: 34rem; }
    slot { display: flex; gap: .6rem; }
    ::slotted(*) { margin-top: var(--space-4); }
  `];
  render() {
    return html`<h2 part="label">${this.label}</h2>${this.detail ? html`<p part="detail">${this.detail}</p>` : nothing}<slot></slot>`;
  }
}

const make = (tag, set = {}, ...inside) => {
  const made = Object.assign(document.createElement(tag), set);
  made.append(...inside);
  return made;
};

/**
 * One of the desktop's icons, by its name:
 *   <clbr-icon name="wifi"></clbr-icon>
 * The icons come with the desktop, so an app draws none and ships none.
 * They are Lucide's, and https://lucide.dev/icons lists every name. An icon
 * is as tall as the text beside it and takes that text's colour: size it
 * with `font-size`, or with `width` and `height`. A name the desktop does
 * not have shows nothing. The picture alone is at /icons/<name>.svg.
 */
class Icon extends HTMLElement {
  static observedAttributes = ["name"];
  connectedCallback() {
    // It is a picture beside words that already say it, unless the app names it.
    if (!this.hasAttribute("aria-label")) this.setAttribute("aria-hidden", "true");
  }
  attributeChangedCallback(_, __, name) {
    // The address is set as a property: a page may not write styles into its HTML.
    if (/^[a-z0-9-]+$/.test(name ?? "")) this.style.setProperty("--icon", `url("/icons/${name}.svg")`);
    else this.style.removeProperty("--icon");
  }
}

/**
 * The picture of an app or a program, for a row that names one. Give it
 * what `apps.list()` gives for that app:
 *   mark.of = app            <clbr-mark .of=${app}></clbr-mark>
 * A program shows its own picture. An app shows the icon its app.json
 * names: `"icon": "wifi"` is one of the desktop's, and `"icon": "icon.svg"`
 * is a small SVG or PNG of its own. With neither, its first letter stands
 * in. So no app writes down what another app looks like.
 */
class Mark extends HTMLElement {
  connectedCallback() {
    this.setAttribute("aria-hidden", "true");
    // What was given before the element was ready is taken now.
    if (Object.hasOwn(this, "of")) {
      const given = this.of;
      delete this.of;
      this.of = given;
    }
  }
  get of() { return this.app ?? null; }
  set of(app) {
    this.app = app;
    const letter = () => make("b", { textContent: (app?.name ?? "").trim().charAt(0).toUpperCase() });
    if (app?.glyph) {
      const icon = make("clbr-icon");
      icon.setAttribute("name", app.glyph);
      return this.replaceChildren(icon);
    }
    if (!app?.icon) return this.replaceChildren(letter());
    const picture = make("img", { src: `/desktop/apps/icon/${encodeURIComponent(app.app)}`, alt: "", decoding: "async" });
    picture.addEventListener("error", () => picture.replaceWith(letter()));
    this.replaceChildren(picture);
  }
}

/**
 * Keep real HTML buttons inside <clbr-tabs aria-label="Source">. A button
 * with aria-pressed="true" marks the current view. Arrows move and activate
 * it, using the same click handler as a pointer.
 */
class Tabs extends HTMLElement {
  connectedCallback() {
    if (!this.hasAttribute("role")) this.setAttribute("role", "group");
    this.addEventListener("keydown", this.keys);
  }

  keys(event) {
    const buttons = [...this.querySelectorAll(":scope > button:enabled:not([hidden])")];
    const at = buttons.indexOf(event.target);
    if (at < 0) return;
    const to = { ArrowLeft: at - 1, ArrowRight: at + 1, Home: 0, End: buttons.length - 1 }[event.key];
    if (to === undefined) return;
    event.preventDefault();
    const next = buttons[(to + buttons.length) % buttons.length];
    next.focus();
    next.click();
  }
}

/**
 * Put a list in the default slot, and add one slot="detail" child when
 * something is selected. The app owns selection. On dismiss, remove the
 * detail child. In a narrow container it replaces the list. Give its
 * close button data-close and mark the selected row with aria-pressed.
 */
class Split extends LitElement {
  static styles = css`
    :host { display: block; container-type: inline-size; min-width: 0; }
    .pair { display: grid; grid-template-columns: minmax(0, 1fr); align-items: start; }
    .list, .detail { min-width: 0; }
    .detail { display: none; overflow-wrap: anywhere; }
    :host([open]) .detail { display: block; }
    :host([open]) .list { display: none; }
    @container (min-width: 49rem) {
      :host([open]) .pair { grid-template-columns: minmax(0, 1fr) min(54%, 35rem); }
      :host([open]) .list { display: block; }
      .detail { position: sticky; top: 0; max-height: var(--detail-height, 80vh); overflow: auto; }
    }
    @media (prefers-reduced-motion: no-preference) {
      :host([open]) .detail { animation: reveal var(--duration-fast) var(--ease-enter); }
      @keyframes reveal { from { opacity: 0; translate: .5rem 0; } }
    }
  `;

  connectedCallback() {
    super.connectedCallback();
    this.addEventListener("keydown", this.keys);
    this.addEventListener("click", this.clicked);
  }

  keys(event) {
    if (event.key === "Escape" && !event.defaultPrevented && this.hasAttribute("open")) {
      event.preventDefault();
      tell(this, "dismiss");
    }
  }

  clicked(event) {
    if (event.target.closest("[data-close]")) tell(this, "dismiss");
    else if (!event.target.closest('[slot="detail"], clbr-tabs')) {
      this.from = event.target.closest("button, clbr-row");
      this.renderRoot.querySelector(".detail").scrollTop = 0;
    }
  }

  sync(event) {
    const detail = event.target.assignedElements()[0];
    const wasOpen = this.hasAttribute("open");
    this.toggleAttribute("open", Boolean(detail));
    if (!detail) {
      if (wasOpen && this.from?.isConnected && document.activeElement === document.body)
        this.from.focus();
      this.from = null;
      return;
    }
    this.from ??= this.querySelector('[aria-pressed="true"]:not(clbr-tabs button), clbr-row[selected]');
    if (!this.renderRoot.querySelector(".list").getClientRects().length)
      detail.querySelector("[data-close]")?.focus();
  }

  render() {
    return html`<div class="pair">
      <div class="list" part="list"><slot></slot></div>
      <div class="detail" part="detail"><slot name="detail" @slotchange=${this.sync}></slot></div>
    </div>`;
  }
}

const elements = { tabs: Tabs, split: Split, app: App, page: Page, list: List, row: Row, choice: Choice, empty: Empty, icon: Icon, mark: Mark };
for (const [name, element] of Object.entries(elements)) customElements.define(`clbr-${name}`, element);

/**
 * Asks the person a question that stops the app until it is answered, and
 * resolves with the answer:
 *   if (await ask({ title: "Delete 3 photos?", text: "They cannot be brought back.", act: "Delete", danger: true })) ...
 *   const password = await ask({ title: "Join Home", field: { label: "Password", type: "password" }, act: "Join" });
 * Without a field it resolves true or false. With one it resolves what was
 * typed, or null when the person backs out. Escape backs out. `cancel`
 * renames the other button.
 */
export function ask({ title, text = "", act = "OK", cancel = "Cancel", danger = false, field = null }) {
  const input = field && make("input", { type: field.type ?? "text", value: field.value ?? "", placeholder: field.placeholder ?? "", required: Boolean(field.required ?? true), autofocus: true });
  if (input) { input.autocomplete = "off"; input.spellcheck = false; }
  const yes = make("button", { textContent: act, value: "yes", className: danger ? "danger" : "primary" });
  const no = make("button", { textContent: cancel, value: "", type: "button" });
  // A destroying answer is never the one a stray Enter gives.
  if (!input) (danger ? no : yes).autofocus = true;
  const dialog = make("dialog", { className: "clbr-ask" },
    make("form", { method: "dialog" },
      make("h2", { textContent: title }),
      ...(text ? [make("p", { textContent: text })] : []),
      ...(input ? [make("label", {}, field.label ?? "", input)] : []),
      make("div", { className: "answers" }, no, yes)));
  no.addEventListener("click", () => dialog.close(""));
  document.body.append(dialog);
  dialog.showModal();
  return new Promise(resolve => dialog.addEventListener("close", () => {
    const agreed = dialog.returnValue === "yes";
    resolve(input ? (agreed ? input.value : null) : agreed);
    // The dialog leaves once its going has been drawn.
    setTimeout(() => dialog.remove(), 400);
  }, { once: true }));
}

let noted = null, leaving = 0;
/** Says in a line at the bottom of the window that something happened. It goes by itself. */
export function note(text) {
  noted ??= document.body.appendChild(make("div", { className: "note", popover: "manual", role: "status" }));
  if (!noted.isConnected) document.body.append(noted);
  noted.textContent = text;
  noted.showPopover();
  clearTimeout(leaving);
  leaving = setTimeout(() => noted.hidePopover(), 2400);
}
