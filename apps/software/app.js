// Software: finds apps and packages, shows what each one is, and installs
// or removes it. The desktop asks for the password. This app never sees it.
// Built with Lit, which the desktop serves at /lit.js.
import { LitElement, html, css, nothing } from "/lit.js";
import "/kit.js";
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

// Editorial choices only. Names, icons and availability come from the local catalog.
const collections = {
  "": ["firefox", "vlc", "thunderbird", "krita", "signal-desktop", "kdenlive"],
  Illustration: ["krita", "inkscape", "gimp", "mypaint"],
  Internet: ["firefox", "chromium", "thunderbird", "falkon", "qutebrowser", "epiphany"],
  Video: ["vlc", "kdenlive", "obs-studio", "mpv", "handbrake"],
  Audio: ["audacity", "ardour", "easyeffects", "rhythmbox"],
  Graphics: ["krita", "inkscape", "blender", "gimp", "darktable"],
};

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
    chosen: { state: true }, detail: { state: true }, scope: { state: true }, collection: { state: true },
    doing: { state: true }, said: { state: true }, pace: { state: true },
    others: { state: true }, otherState: { state: true }, otherTrouble: { state: true },
  };
  createRenderRoot() { return this; }

  constructor() {
    super();
    Object.assign(this, { place: "find", query: "", rows: [], state: "idle", trouble: "", chosen: null, detail: null, scope: "apps", collection: "", doing: null, said: null, pace: null, others: [], otherState: "idle", otherTrouble: "" });
    this.turn = 0;
  }

  connectedCallback() {
    super.connectedCallback();
    this.unwatch = watch("packages.progress", pace => this.paced(pace));
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    this.unwatch?.();
    clearInterval(this.counting);
    clearTimeout(this.waiting);
    this.turn++;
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

  willUpdate(changed) {
    if (changed.has("place") || changed.has("query") || changed.has("collection")) {
      this.switchTo("apps");
      this.rows = [];
      this.others = [];
      this.look();
      this.closest("main")?.scrollTo(0, 0);
    }
  }

  /** Asks the desktop again. Only the newest answer is kept. */
  async look() {
    const turn = ++this.turn, words = this.query.trim().toLowerCase();
    clearTimeout(this.waiting);
    if (this.place !== "find" || words.length < 2) Object.assign(this, { others: [], otherState: "idle" });
    else {
      // Only send the query once typing has stopped.
      if (!this.others.length) this.otherState = "looking";
      this.waiting = setTimeout(() => this.community(words, turn), 350);
    }
    if (!this.rows.length) this.state = "looking";

    try {
      let rows = this.place === "have" ? await packages.installed()
        : words ? await packages.search(words) : await packages.lookup(collections[this.collection]);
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
      if (this.chosen && !this.shown()) this.close();
    } catch (error) {
      if (turn !== this.turn) return;
      Object.assign(this, { others: [], otherState: "trouble", otherTrouble: error.message });
      if (this.scope === "community") this.close();
    }
  }

  show(rows, state, trouble = "") {
    Object.assign(this, { rows, state, trouble });
    if (this.chosen && !this.shown()) this.close();
    if (state === "ready" && !this.collection && !this.chosen && this.scope === "apps"
        && rows.length && !rows.some(row => row.app)) this.scope = "packages";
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
    this.chosen = this.detail = null;
  }

  keys(event) {
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (!step || !event.target.matches(".row")) return;
    const rows = [...this.querySelectorAll(".row")];
    const next = rows[rows.indexOf(event.target) + step];
    if (next) {
      event.preventDefault();
      next.focus();
      if (this.chosen) next.click();
    }
  }

  render() {
    const apps = this.rows.filter(row => row.app), rest = this.rows.filter(row => !row.app);
    const searching = this.place === "find" && this.query.trim().length >= 2;
    const tabs = [["apps", "Apps", apps.length], ["packages", "Packages", rest.length]];
    if (searching) tabs.push(["community", "Community", null]);
    const home = this.place === "find" && !this.query.trim() && !this.collection;
    const list = this.collection || home ? this.rows : this.scope === "apps" ? apps : rest;
    const title = home ? "Everyday essentials" : this.collection || (this.scope === "apps" ? "Apps" : "Packages");
    return html`
      <clbr-split @dismiss=${this.close}>
        <section class="list" aria-busy=${this.state === "looking"} @keydown=${this.keys}>
          ${home ? this.explore() : this.collection ? html`
            <button class="plain" @click=${() => this.collection = ""}><clbr-icon name="arrow-left"></clbr-icon> Explore</button>` : html`
            <clbr-tabs aria-label="Results">
              ${tabs.map(([id, label, count]) => html`
                <button aria-pressed=${this.scope === id} @click=${() => this.switchTo(id)}>
                  ${label}${count == null ? "" : " " + count + (count >= 40 && this.place === "find" ? "+" : "")}
                </button>`)}
            </clbr-tabs>`}
          ${this.scope === "community" ? this.community_group()
            : this.state === "trouble" ? html`<p role="alert">${this.trouble}</p>`
            : this.state === "looking" ? html`<p role="status">Reading the list of software…</p>`
            : list.length ? this.group(title, list)
            : html`<clbr-empty label=${"No " + title.toLowerCase() + " found"}
                detail=${searching ? "Try another search or check Community." : "Try a different search."}></clbr-empty>`}
        </section>
        ${this.pane()}
      </clbr-split>`;
  }

  explore() {
    const categories = [["Internet", "globe"], ["Video", "clapperboard"], ["Audio", "audio-lines"], ["Graphics", "palette"]];
    return html`<div class="explore">
      <button class="feature" @click=${() => this.collection = "Illustration"}>
        <span><clbr-icon name="brush"></clbr-icon> Creative tools</span>
        <strong>Draw, paint<br>and illustrate</strong>
        Explore the collection <clbr-icon name="arrow-right"></clbr-icon>
      </button>
      <h2>Categories</h2>
      <div class="categories">${categories.map(([name, icon]) => html`
        <button @click=${() => this.collection = name}><clbr-icon name=${icon}></clbr-icon> ${name}</button>`)}</div>
    </div>`;
  }

  switchTo(scope) {
    this.scope = scope;
    this.chosen = this.detail = null;
  }

  /** What the community's packages have, under what Arch Linux itself has. */
  community_group() {
    if (this.place !== "find" || this.otherState === "idle") return nothing;
    const title = html`<h3>Community builds</h3>`, others = this.extra();
    if (this.otherState === "looking") return html`${title}<p class="scope">Looking in the community's packages…</p>`;
    if (this.otherState === "trouble") return html`${title}<p class="scope" role="alert">${this.otherTrouble}</p>`;
    if (!others.length) return html`${title}<p class="scope">No community builds found.</p>`;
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

  group(title, rows) {
    return html`
      <h3>${title}</h3>
      <ul class="rows">${rows.map(row => html`
        <li><button type="button" class="row" aria-pressed=${row.package === this.chosen} @click=${() => this.choose(row)}>
          <software-icon .package=${row.package} .name=${row.name} .has=${row.icon}></software-icon>
          <span class="what"><strong>${row.name}</strong><span>${row.about}</span></span>
          ${row.app ? html`<span class="who">${row.maker ?? row.package}</span>` : nothing}
          ${row.installed ? html`<span class="mark ${row.newer ? "newer" : ""}">${row.newer ? "Update ready" : "Installed"}</span>` : nothing}
        </button></li>`)}
      </ul>`;
  }

  /** A community build: who looks after it, how many trust it and how old it is. */
  community_pane(row) {
    const fact = (name, value) => value ? html`<div><dt>${name}</dt><dd class="text">${value}</dd></div>` : nothing;
    const when = seconds => seconds ? new Date(seconds * 1000).toLocaleDateString(undefined, { dateStyle: "medium" }) : "";
    const years = row.added ? Math.floor((Date.now() / 1000 - row.added) / 31557600) : 0;
    const age = row.added ? `${when(row.added)}${years >= 1 ? `, ${years} ${years === 1 ? "year" : "years"} ago` : ""}` : "";
    return html`
      <aside slot="detail" class="pane" aria-label=${row.name}>
        <button type="button" class="plain" data-close aria-label="Close details"><clbr-icon name="x"></clbr-icon></button>
        <software-icon large .package=${row.package} .name=${row.name} .has=${row.icon}></software-icon>
        <h2>${row.name}</h2>
        <p class="by">a community build</p>
        <p class="about">${row.about}</p>
        <p class="caution">A member of the community wrote the recipe that builds this, and it runs on this
          computer. Arch Linux does not check it. Look at who keeps it, how many people vouch for it and
          how long it has been there.</p>
        ${this.act(row)}
        <clbr-details><dl>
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
        </dl></clbr-details>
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
      <aside slot="detail" class="pane" aria-label=${row.name}>
        <button type="button" class="plain" data-close aria-label="Close details"><clbr-icon name="x"></clbr-icon></button>
        <software-icon large .package=${row.package} .name=${row.name} .has=${row.icon}></software-icon>
        <h2>${row.name}</h2>
        ${row.maker ? html`<p class="by">by ${row.maker}</p>` : nothing}
        <p class="about">${row.about}</p>
        <p class="mark ${row.newer ? "newer" : ""}">${row.installed ? (row.newer ? "Installed, with an update ready" : "Installed") : nothing}</p>
        ${this.act(row)}
        <clbr-details><dl>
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
        </dl></clbr-details>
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
const query = document.querySelector("#query");
const places = [...document.querySelectorAll("clbr-tabs [data-place]")];

let typing = 0;
query.addEventListener("input", () => {
  clearTimeout(typing);
  view.close();
  typing = setTimeout(() => Object.assign(view, { query: query.value, collection: "" }), 110);
});
// Down from the field goes into the results.
query.addEventListener("keydown", event => {
  if (event.key === "Escape" && view.chosen) {
    event.preventDefault();
    return view.close();
  }
  if (event.key !== "ArrowDown") return;
  event.preventDefault();
  view.querySelector(".row")?.focus();
});
// Coming back to the window tries again what was refused or failed.
addEventListener("focus", () => view.again());
for (const place of places) place.addEventListener("click", () => {
  clearTimeout(typing);
  for (const each of places) each.ariaPressed = String(each === place);
  query.placeholder = place.dataset.place === "find" ? "Search apps and packages" : "Filter installed software";
  query.value = "";
  view.switchTo("apps");
  Object.assign(view, { place: place.dataset.place, query: "", collection: "" });
  query.focus();
});
