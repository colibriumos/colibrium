// Software: finds apps and packages, shows what each one is, and installs
// or removes it. The desktop asks for the password. This app never sees it.
// Built with Lit, which the desktop serves at /lit.js.
import { LitElement, html, css, nothing } from "/lit.js";
import { packages, watch } from "/desktop.js";

/** An app's picture, or its first letter when the catalog has none. */
class Icon extends LitElement {
  static properties = { package: {}, name: {}, has: { type: Boolean }, large: { type: Boolean }, failed: { state: true } };
  static styles = css`
    :host { display: inline-grid; flex: none; width: var(--size, 2.75rem); aspect-ratio: 1; }
    img { width: 100%; height: 100%; object-fit: contain; -webkit-user-drag: none; }
    span {
      display: grid; place-items: center; border-radius: 24%;
      background: var(--fill); color: var(--quiet); text-transform: uppercase;
      font: 600 calc(var(--size, 2.75rem) * .42) / 1 var(--text);
    }
  `;
  willUpdate(changed) {
    if (changed.has("package")) this.failed = false;
  }
  render() {
    if (this.has && !this.failed)
      return html`<img src=${packages.icon(this.package, !this.large)} alt="" decoding="async" @error=${() => this.failed = true}>`;
    return html`<span aria-hidden="true">${(this.name || this.package || "?").slice(0, 1)}</span>`;
  }
}
customElements.define("software-icon", Icon);

/** How many packages that are not apps show under the apps before the rest are asked for. */
const FEW = 6;

/** What each step of a change is called while the person waits. */
const STEPS = {
  preparing: "Getting ready",
  asking: "Waiting for your password",
  needs: "Installing what it needs to be built",
  downloading: "Downloading",
  unpacking: "Unpacking",
  building: "Building",
  packing: "Packing it up",
  installing: "Installing",
  removing: "Removing",
};

const day = built => {
  const when = new Date(built);
  return Number.isNaN(when.getTime()) ? built : when.toLocaleDateString(undefined, { dateStyle: "medium" });
};

/**
 * The list and the pane beside it. `place` is "find" or "have", and `query`
 * is what the person typed. It draws into the page itself, so the desktop's
 * look styles it.
 */
class View extends LitElement {
  static properties = {
    place: {}, query: {},
    rows: { state: true }, state: { state: true }, trouble: { state: true },
    chosen: { state: true }, detail: { state: true }, all: { state: true },
    doing: { state: true }, said: { state: true }, pace: { state: true },
    others: { state: true }, otherState: { state: true }, otherTrouble: { state: true },
  };
  createRenderRoot() { return this; }

  constructor() {
    super();
    Object.assign(this, { place: "find", query: "", rows: [], state: "idle", trouble: "", chosen: null, detail: null, all: false, doing: null, said: null, pace: null, others: [], otherState: "idle", otherTrouble: "" });
    this.turn = 0;
    // The desktop reads its list of software now, so the first search does not wait for it.
    packages.search("").catch(() => {});
  }

  connectedCallback() {
    super.connectedCallback();
    this.unwatch = watch("packages.progress", pace => this.paced(pace));
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    this.unwatch?.();
    clearInterval(this.counting);
  }

  /**
   * The desktop says how far the change that is running has come. A change
   * goes on when this window is closed, so one that was already running
   * when it opened is shown too, and the list is read again when it ends.
   */
  paced(pace) {
    this.pace = pace;
    // While a change runs, the minutes it shows are counted again now and then.
    clearInterval(this.counting);
    if (pace) this.counting = setInterval(() => this.requestUpdate(), 20000);
    if (pace && !this.doing) this.doing = { name: pace.package, work: pace.work, found: true };
    if (pace || !this.doing?.found) return;
    const name = this.doing.name;
    this.doing = null;
    this.look().then(() => this.chosen === name && packages.info(name))
      .then(detail => { if (detail && this.chosen === name) this.detail = detail; })
      .catch(() => { /* The pane keeps what it had. */ });
  }

  updated(changed) {
    if (changed.has("place") || changed.has("query")) { this.all = false; this.look(); }
    this.classList.toggle("open", this.shown() !== undefined);
  }

  /** Asks the desktop again. Only the newest answer is kept. */
  async look() {
    const turn = ++this.turn, words = this.query.trim().toLowerCase();
    clearTimeout(this.waiting);
    if (this.place !== "find" || words.length < 2) Object.assign(this, { others: [], otherState: "idle" });
    else {
      // The community's packages are asked for once the typing has stopped, since each search there
      // leaves the computer. Until the answer comes, what was found before is narrowed to the new words.
      const each = words.split(/\s+/);
      const has = row => each.every(word => `${row.package} ${row.about}`.toLowerCase().includes(word));
      Object.assign(this, { others: this.others.filter(has), otherState: "looking" });
      this.waiting = setTimeout(() => this.community(words, turn), 350);
    }
    if (this.place === "find" && !words) return this.show([], "idle");
    if (this.state !== "ready") this.state = "looking";
    try {
      let rows = this.place === "find" ? await packages.search(words) : await packages.installed();
      if (turn !== this.turn) return;
      if (this.place === "have" && words) {
        const has = row => `${row.name}\n${row.package}\n${row.about}`.toLowerCase().includes(words);
        rows = rows.filter(has);
      }
      this.show(rows, "ready");
    } catch (error) {
      if (turn === this.turn) this.show([], "trouble", error.message);
    }
  }

  /** Looks through the community's packages for the same words. */
  async community(words, turn) {
    if (turn !== this.turn) return;
    try {
      const found = await packages.community(words);
      if (turn !== this.turn) return;
      Object.assign(this, { others: found, otherState: "ready" });
    } catch (error) {
      if (turn === this.turn) Object.assign(this, { others: [], otherState: "trouble", otherTrouble: error.message });
    }
  }

  show(rows, state, trouble = "") {
    Object.assign(this, { rows, state, trouble });
    const apps = rows.filter(row => row.app).length;
    this.dispatchEvent(new CustomEvent("found", { detail: state === "ready" ? [apps, rows.length - apps] : null }));
  }

  /** The community's packages that are not already among Arch Linux's or the installed ones above. */
  extra() {
    const known = new Set(this.rows.map(row => row.package));
    return this.others.filter(row => !known.has(row.package));
  }

  /** Looks again after a refusal or a failure, since the person may have changed what is allowed. */
  again() {
    if (this.state === "trouble" || this.otherState === "trouble") this.look();
  }

  shown() {
    return [...this.rows, ...this.extra()].find(row => row.package === this.chosen);
  }

  async choose(row) {
    if (this.chosen === row.package) return this.close();
    Object.assign(this, { chosen: row.package, detail: null });
    // Everything known about a community build came with the search.
    if (row.community) return;
    try {
      const detail = await packages.info(row.package);
      if (this.chosen === row.package) this.detail = detail;
    } catch (error) {
      if (this.chosen === row.package) this.detail = { failed: error.message };
    }
  }

  /**
   * Installs or removes one package. The desktop shows what will change and
   * asks for the password. Whatever it answers is said in the pane.
   */
  async change(work, row) {
    if (this.doing) return;
    const name = row.package;
    Object.assign(this, { doing: { name, work }, said: null });
    try {
      await packages[work](name);
      this.said = { name, text: work === "remove" ? `${row.name} was removed.` : `${row.name} is installed.` };
    } catch (error) {
      this.said = { name, text: error.message, failed: true };
    }
    this.doing = null;
    await this.look();
    if (this.chosen !== name) return;
    try {
      const detail = await packages.info(name);
      if (this.chosen === name) this.detail = detail;
    } catch { /* The pane keeps what it had. */ }
  }

  close() {
    const from = this.querySelector(".row[aria-pressed=true]");
    Object.assign(this, { chosen: null, detail: null });
    from?.focus();
  }

  /** Up and down move through the rows. Escape closes the pane. */
  keys(event) {
    if (event.key === "Escape" && this.chosen) return this.close();
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (!step) return;
    const rows = [...this.querySelectorAll(".row")];
    const next = rows[rows.indexOf(document.activeElement) + step];
    if (next) { event.preventDefault(); next.focus(); }
  }

  render() {
    const apps = this.rows.filter(row => row.app), rest = this.rows.filter(row => !row.app);
    const finding = this.place === "find";
    return html`
      <section class="list" aria-busy=${this.state === "looking"} @keydown=${this.keys}>
        ${this.says()}
        ${this.group("Apps", apps)}
        ${this.group(finding ? "Other packages" : "Packages you asked for", rest, finding && apps.length ? FEW : Infinity)}
        ${this.community_group()}
      </section>
      ${this.pane()}`;
  }

  says() {
    const words = this.query.trim();
    if (this.state === "trouble") return html`<p class="says" role="alert">${this.trouble}</p>`;
    if (this.state === "looking" && !this.rows.length) return html`<p class="says">Reading the list of software…</p>`;
    if (this.state === "idle") return html`
      <div class="says">
        <h2>What do you need?</h2>
        <p>Type a name, or what it is for: browser, video, pdf.</p>
      </div>`;
    const finding = this.place === "find";
    // While the community's packages are still being looked through, or have some, it is too soon to say.
    if (finding && (this.otherState === "looking" || this.extra().length)) return nothing;
    if (this.state === "ready" && !this.rows.length) return html`
      <div class="says">
        <h2>Nothing matches “${words}”</h2>
        <p>${!finding ? "Nothing on this computer has that in its name."
          : this.otherState === "ready" ? "Not in Arch Linux's own packages, and not in the community's."
          : "Not in Arch Linux's own packages."}</p>
      </div>`;
    return nothing;
  }

  /** What the community's packages have, under what Arch Linux itself has. */
  community_group() {
    if (this.place !== "find" || this.otherState === "idle") return nothing;
    const title = html`<h3>Community builds</h3>`, others = this.extra();
    if (this.otherState === "looking" && !others.length) return html`${title}<p class="scope">Looking in the community's packages…</p>`;
    if (this.otherState === "trouble") return html`${title}<p class="scope" role="alert">${this.otherTrouble}</p>`;
    if (!others.length) return this.rows.length ? html`${title}<p class="scope">The community has nothing more for this.</p>` : nothing;
    const some = (count, one, many) => `${count.toLocaleString()} ${count === 1 ? one : many}`;
    return html`
      ${title}
      <p class="scope">From the AUR. A member of the community wrote the recipe for each, and Arch Linux does not check them.</p>
      <ul class="rows">${others.map(row => html`
        <li><button type="button" class="row" aria-pressed=${row.package === this.chosen} @click=${() => this.choose(row)}>
          <software-icon .package=${row.package} .name=${row.name} .has=${row.icon}></software-icon>
          <span class="what"><strong>${row.name}</strong><span>${row.about}</span></span>
          <span class="who">${some(row.votes, "vote", "votes")}</span>
          <span class="mark ${row.flagged ? "newer" : "community"}">${row.flagged ? "Out of date" : "Community"}</span>
        </button></li>`)}
      </ul>`;
  }

  /** A titled list. Past `few` rows the rest wait behind a button. */
  group(title, rows, few = Infinity) {
    if (!rows.length) return nothing;
    const held = this.all || rows.length <= few + 2 ? 0 : rows.length - few;
    return html`
      <h3>${title}</h3>
      <ul class="rows">${rows.slice(0, held ? few : rows.length).map(row => html`
        <li><button type="button" class="row" aria-pressed=${row.package === this.chosen} @click=${() => this.choose(row)}>
          <software-icon .package=${row.package} .name=${row.name} .has=${row.icon}></software-icon>
          <span class="what"><strong>${row.name}</strong><span>${row.about}</span></span>
          ${row.app ? html`<span class="who">${row.maker ?? row.package}</span>` : nothing}
          ${row.installed ? html`<span class="mark ${row.newer ? "newer" : ""}">${row.newer ? "Update ready" : "Installed"}</span>` : nothing}
        </button></li>`)}
        ${held ? html`<li><button type="button" class="row more" @click=${() => this.all = true}>Show ${held} more</button></li>` : nothing}
      </ul>`;
  }

  /** A community build: who looks after it, how many trust it and how old it is. */
  community_pane(row) {
    const fact = (name, value) => value ? html`<div><dt>${name}</dt><dd class="text">${value}</dd></div>` : nothing;
    const when = seconds => seconds ? new Date(seconds * 1000).toLocaleDateString(undefined, { dateStyle: "medium" }) : "";
    const years = row.added ? Math.floor((Date.now() / 1000 - row.added) / 31557600) : 0;
    const age = row.added ? `${when(row.added)}${years >= 1 ? `, ${years} ${years === 1 ? "year" : "years"} ago` : ""}` : "";
    return html`
      <aside class="pane" aria-label=${row.name} @keydown=${this.keys}>
        <button type="button" class="plain" @click=${this.close}>Close</button>
        <software-icon large .package=${row.package} .name=${row.name} .has=${row.icon}></software-icon>
        <h2>${row.name}</h2>
        <p class="by">a community build</p>
        <p class="about">${row.about}</p>
        <p class="caution">A member of the community wrote the recipe that builds this, and it runs on this
          computer. Arch Linux does not check it. Look at who keeps it, how many people vouch for it and
          how long it has been there.</p>
        ${this.act(row)}
        <dl>
          ${fact("Package", row.package)}
          ${fact("Version", row.version)}
          ${fact("From", "The AUR, the community's packages")}
          ${fact("Kept by", row.maintainer ?? "Nobody. It has been given up.")}
          ${fact("Vouched for", `${row.votes.toLocaleString()} ${row.votes === 1 ? "vote" : "votes"}`)}
          ${fact("There since", age)}
          ${fact("Last changed", when(row.changed))}
          ${fact("Out of date", row.flagged ? `Marked so on ${when(row.flagged)}` : "")}
          ${fact("Website", row.site)}
          ${fact("Its page", row.page)}
        </dl>
      </aside>`;
  }

  pane() {
    const row = this.shown();
    if (!row) return nothing;
    if (row.community) return this.community_pane(row);
    const more = this.detail ?? {};
    const fact = (name, value) => value ? html`<div><dt>${name}</dt><dd class="text">${value}</dd></div>` : nothing;
    const version = more.have && more.have !== row.version ? `${row.version}. You have ${more.have}` : row.version;
    const size = more.size && `${more.size} installed${more.download ? `, ${more.download} to download` : ""}`;
    return html`
      <aside class="pane" aria-label=${row.name} @keydown=${this.keys}>
        <button type="button" class="plain" @click=${this.close}>Close</button>
        <software-icon large .package=${row.package} .name=${row.name} .has=${row.icon}></software-icon>
        <h2>${row.name}</h2>
        ${row.maker ? html`<p class="by">by ${row.maker}</p>` : nothing}
        <p class="about">${row.about}</p>
        <p class="mark ${row.newer ? "newer" : ""}">${row.installed ? (row.newer ? "Installed, with an update ready" : "Installed") : nothing}</p>
        ${this.act(row)}
        <dl>
          ${fact("Package", row.package)}
          ${fact("Version", version)}
          ${fact("From", row.repo === "community"
            ? "The AUR. A community build, made on this computer"
            : `Arch Linux, ${row.repo}${more.signed ? ". Signed" : ""}`)}
          ${fact("Size", size)}
          ${fact("Needs", more.needs ? `${more.needs} other ${more.needs === 1 ? "package" : "packages"}` : "")}
          ${fact("Licence", more.license)}
          ${fact("Website", more.site)}
          ${fact("Packaged by", more.packager && `${more.packager}${more.built ? `, ${day(more.built)}` : ""}`)}
        </dl>
        ${more.failed ? html`<p role="alert">${more.failed}</p>` : nothing}
        ${(more.text ?? "").split("\n").filter(Boolean).map(line => html`<p class="text">${line}</p>`)}
      </aside>`;
  }

  /** Where the change is now: a line that fills, the step in words, and what comes next. */
  steps() {
    const pace = this.pace?.package === this.doing.name ? this.pace : null;
    const step = pace?.step ?? "preparing", share = pace?.share ?? null;
    const asking = step === "asking";
    const percent = share === null ? "" : `, ${Math.round(share * 100)}%`;
    // A step that cannot say how far it is says how long it has run, so it does not look stopped.
    const minutes = share === null && !asking && pace?.since ? Math.floor((Date.now() - pace.since) / 60000) : 0;
    const run = minutes > 0 ? `, ${minutes} min so far` : "";
    // A community build takes the password once, then is made and installed with no more asked.
    const later = this.doing.work === "build" && !asking && step !== "preparing"
      ? "It is made on this computer and installed when it is ready. A large program can take half an hour: the build gets part of the computer, so the rest stays quick. Your password is not asked again."
      : "";
    return html`
      <div class="pace" role="status">
        <progress max="1" value=${asking ? 0 : share ?? nothing}></progress>
        <p class="note now">${STEPS[step] ?? "Working"}${percent}${run}</p>
        ${later ? html`<p class="note">${later}</p>` : nothing}
      </div>`;
  }

  /** The button that installs or removes, and what came of the last try. */
  act(row) {
    const work = row.installed ? "remove" : row.community ? "build" : "install";
    const mine = this.doing?.name === row.package;
    const label = mine
      ? (this.doing.work === "remove" ? "Removing…" : "Installing…")
      : (row.installed ? "Remove" : "Install");
    const said = this.said?.name === row.package ? this.said : null;
    return html`
      <div class="act">
        <button type="button" class=${row.installed ? "danger" : "primary"} ?disabled=${Boolean(this.doing)}
          @click=${() => this.change(work, row)}>${label}</button>
        ${mine ? this.steps() : nothing}
        ${!mine && this.doing ? html`<p class="note">Waiting for ${this.doing.name} to finish.</p>` : nothing}
        ${said ? html`<p class="note ${said.failed ? "failed" : "done"}" role=${said.failed ? "alert" : "status"}>${said.text}</p>` : nothing}
      </div>`;
  }
}
customElements.define("software-view", View);

const view = document.querySelector("software-view");
const query = document.querySelector("#query"), count = document.querySelector("#count");
const places = [...document.querySelectorAll("nav [data-place]")];

let typing = 0;
query.addEventListener("input", () => {
  clearTimeout(typing);
  typing = setTimeout(() => view.query = query.value, 110);
});
// Down from the field goes into the results.
query.addEventListener("keydown", event => {
  if (event.key !== "ArrowDown") return;
  event.preventDefault();
  view.querySelector(".row")?.focus();
});
// Coming back to the window tries again what was refused or failed.
addEventListener("focus", () => view.again());
view.addEventListener("found", event => {
  if (!event.detail) return count.textContent = "";
  const some = (many, one, more) => many ? `${many}${many >= 40 ? " or more" : ""} ${many === 1 ? one : more}` : "";
  const [apps, rest] = event.detail;
  count.textContent = [some(apps, "app", "apps"), some(rest, "package", "packages")].filter(Boolean).join(", ");
});
for (const place of places) place.addEventListener("click", () => {
  for (const each of places) each === place ? each.setAttribute("aria-current", "page") : each.removeAttribute("aria-current");
  const finding = place.dataset.place === "find";
  query.placeholder = finding ? "Search apps and packages" : "Filter what is on this computer";
  query.value = "";
  Object.assign(view, { place: place.dataset.place, query: "" });
  query.focus();
});
