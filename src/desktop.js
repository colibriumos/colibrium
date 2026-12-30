// The desktop's API for apps. Load it with:
//   import { system, watch } from "/desktop.js";
// Every call goes to the desktop, which decides whether this app may make it.
// A call the person has not allowed rejects with a NotAllowedError that says why.
const refusal = ({ error, message }) => error === "TypeError" ? new TypeError(message) : new DOMException(message, error);

async function call(name, input = null) {
  const reply = await fetch(`/desktop/${name}`, { method: "POST", body: JSON.stringify(input) });
  const output = await reply.json();
  if (reply.ok) return output;
  throw refusal(output);
}

/** Every value and call the desktop offers: [{ name, kind, access, background, about }].
 * `background` says whether a backend may use it. */
export const describe = () => call("desktop.describe");

/**
 * Watches a value the desktop keeps, such as "system.stats". `changed` hears
 * the value now and again each time it changes, with nothing asked in between.
 * It rests while the window is hidden and catches up when it shows again.
 * `stopped` hears why if the desktop ends it, as when the person turns the
 * access off. Returns a function that stops watching.
 */
export function watch(name, changed, stopped = () => {}) {
  let line = null, over = false;
  const end = () => { line?.abort(); line = null; };
  async function listen() {
    const mine = line = new AbortController();
    try {
      const reply = await fetch(`/desktop/watch/${name}`, { signal: mine.signal });
      if (!reply.ok) throw refusal(await reply.json());
      const text = reply.body.pipeThrough(new TextDecoderStream()).getReader();
      for (let rest = "", part; !(part = await text.read()).done;) {
        const lines = (rest + part.value).split("\n");
        rest = lines.pop();
        for (const each of lines) {
          const message = JSON.parse(each);
          if (message.error) throw refusal(message);
          changed(message.value);
        }
      }
      // The desktop let go without a reason. Take the line up again shortly.
      if (line === mine) setTimeout(() => line === mine && listen(), 1000);
    } catch (error) {
      if (line !== mine) return;
      stop();
      stopped(error);
    }
  }
  const seen = () => { end(); if (!document.hidden || location.pathname === "/desktop/backend.html") listen(); };
  function stop() {
    over = true;
    end();
    document.removeEventListener("visibilitychange", seen);
  }
  document.addEventListener("visibilitychange", seen);
  seen();
  return () => over || stop();
}

/** Standard fetch through the same manifest-checked HTTPS path in every context. */
export const network = { fetch: (...args) => fetch(...args) };

/** JSON shared by this app's windows, tabs and backend. Requires storage. */
export const storage = {
  get: key => call("storage.get", { key }),
  set: (key, value) => call("storage.set", { key, value }),
  remove: key => call("storage.remove", { key }),
};

/** Live events within this app. Store state separately for late joiners. */
const listeners = new Map();
let disconnect;
export const events = {
  emit: (name, data = null) => call("events.emit", { name, data }),
  on(name, receive, stopped = () => {}) {
    const token = {};
    listeners.set(token, { name, receive, stopped });
    disconnect ??= watch("events", event => {
      for (const listener of [...listeners.values()]) {
        if (listener.name === event.name) queueMicrotask(() => listener.receive(event.data));
      }
    }, error => {
      const active = [...listeners.values()];
      listeners.clear();
      disconnect = null;
      for (const listener of active) listener.stopped(error);
    });
    return () => {
      listeners.delete(token);
      if (!listeners.size) {
        disconnect?.();
        disconnect = null;
      }
    };
  },
};

export const system = {
  /**
   * How busy this computer is: { cpu: { threads, load }, memory: { total, available } }.
   * Load runs from 0 to 1 and memory is in bytes. List "system.stats" in app.json.
   * The desktop asks the person the first time.
   */
  stats: () => call("system.stats"),
};

export const apps = {
  /**
   * Every installed app: [{ app, name, surface }]. After the desktop's own
   * come the programs installed on this computer, such as a browser, each
   * with { program: true, about, icon } and a name ending in ".desktop".
   * An app also says how it `opens` ("tile", "panel", "popup" or null), what it is
   * for (`about`, `words`, and `kind`: "settings" or "app"), and its
   * picture: `glyph` names one of the desktop's icons, and `icon` says it
   * has a picture of its own. Hand the whole thing to <clbr-mark> from
   * /kit.js to show the right one. List "apps.list" in app.json.
   */
  list: () => call("apps.list"),
  /**
   * Opens an installed app by the name `list` gives it. A program starts
   * as the person, outside the limits the desktop puts on its own apps.
   * List "apps.open" in app.json.
   */
  open: app => call("apps.open", { app }),
  /** The address of the picture of a program or an app, for one with `icon`. */
  icon: app => `/desktop/apps/icon/${encodeURIComponent(app)}`,
};

/**
 * The one file this app holds: the one the person opened it with, or the
 * one they picked since in the desktop's own window. An app says which kinds it
 * shows in app.json, under "opens": ["image/png", "application/pdf"], and
 * which of them it writes back, under "edits": ["text/plain"]. Every file
 * of text is "text/plain" here, whatever its name ends with. Only an app
 * that comes with the desktop is opened with a file.
 */
export const files = {
  /**
   * Gives { name, type, size, edits, address }, or null when the app was
   * opened by itself. `address` is where the bytes are: use it as the
   * source of an image, or fetch it. No other file can be read. `edits`
   * says whether `save` may write it. It refuses with why when the file
   * the app was given cannot be shown.
   */
  opened: () => call("files.opened"),
  /**
   * Writes `text` to that file, in place of all that was in it, and gives
   * { size }. It rejects with an InvalidStateError when something else
   * changed the file since the app read it: ask the person, then save
   * again with { over: true }. It rejects with a NotAllowedError when
   * the app may not write the file.
   */
  async save(text, { over = false } = {}) {
    const reply = await fetch(`/desktop/opened${over ? "/over" : ""}`, { method: "PUT", body: text });
    const output = await reply.json();
    if (reply.ok) return output;
    throw refusal(output);
  },
  /**
   * Shows the person the window to pick a file in, with the kinds the
   * app opens. The file they pick takes the place of the one the app
   * held: it gives what `opened` gives, or null when they picked none.
   * The page names no file and no folder. It refuses with why when the
   * file they picked cannot be shown, and the app holds what it held.
   */
  pick: () => call("files.pick"),
  /**
   * Saves `text` as a new file. The person says where, in the window to
   * save in, which offers `name`: a name, with no folder. The app holds
   * that file from then on: it gives what `opened` gives, or null when
   * they chose no place. Only for an app that edits text.
   */
  async saveAs(text, { name = "Untitled" } = {}) {
    if (!await call("files.place", { name })) return null;
    const reply = await fetch("/desktop/opened/new", { method: "PUT", body: text });
    const output = await reply.json();
    if (reply.ok) return output;
    throw refusal(output);
  },
};

/**
 * Apps made out of websites. Only the desktop's own Websites app may use
 * these: a website runs with the whole network and can look like any
 * other, so the person makes one themselves.
 */
export const sites = {
  /** The websites the person made apps of: [{ app, name, address, host, also, glyph, icon }]. Hand one to <clbr-mark>. */
  list: () => call("sites.list"),
  /**
   * Looks an address up, as a person types one: "gmail.com". Gives
   * { address, host, name, picture, also }: the address made whole, what
   * the site is called, its picture to show or null, and the other hosts
   * the address led through. It refuses with why when the site is not there.
   */
  look: address => call("sites.look", { address }),
  /** Makes an app of the website last looked up at this address, under this name. Gives { app }. */
  add: (address, name) => call("sites.add", { address, name }),
  /** Closes and removes a website's app, with the sign-in the site kept here. Gives { name }. */
  remove: app => call("sites.remove", { app }),
  /** Opens a website's app. */
  open: app => call("sites.open", { app }),
};

/**
 * Apps made out of terminal commands. Only the desktop's own Commands app
 * may use these: such an app runs its command as the person's terminal
 * does, with nothing held back, so the person makes one themselves.
 */
export const commands = {
  /** The commands the person made apps of: [{ app, name, command, glyph, icon }]. Hand one to <clbr-mark>. */
  list: () => call("commands.list"),
  /**
   * Looks at a command, as a person types one: "btop". Gives
   * { command, name, program, picture, glyph }: the command as it will be
   * run, what to call the app, the program it starts or null, and that
   * program's picture to show or null. It refuses with why when the
   * person's shell does not find the program.
   */
  look: command => call("commands.look", { command }),
  /** Makes an app of this command under this name. Show the command in full first. Gives { app }. */
  add: (command, name) => call("commands.add", { command, name }),
  /** Closes and removes a command's app, which ends what it runs. Gives { name }. */
  remove: app => call("commands.remove", { app }),
  /** Opens a command's app. */
  open: app => call("commands.open", { app }),
};

export const workspaces = {
  /** Brings workspace 1 to 10 to the screen. List "workspaces" in app.json, and watch "workspaces" to follow them. */
  show: id => call("workspaces.show", { id }),
};

/**
 * Shows the person a notification from this app: a title and, if you like,
 * a body. Gives { id }. List "notifications.send" in app.json.
 */
export const notify = (title, body = "") => call("notifications.send", { title, body });

export const notifications = {
  /**
   * Takes a notification away for good. List "notifications" in app.json, and
   * watch "notifications" for [{ id, app, name, title, body, time }], newest first.
   * One the desktop keeps up until something is over also has `stays: true`.
   */
  dismiss: id => call("notifications.dismiss", { id }),
  /** Time out a banner without removing it from history. */
  expire: id => call("notifications.expire", { id }),
  /** Watch "notifications.history" for this session's notices with a read flag.
   * List "notifications.history" in app.json. Use read, unread or clear on the ids shown. */
  update: (ids, action) => call("notifications.update", { ids, action }),
};

export const programs = {
  /**
   * Closes a program that is running, by the `start` the watched list gives
   * it: every process of that start is asked to close. It resolves once
   * the desktop has asked, not once the program has gone, which the list
   * then shows. List "programs.quit" in app.json. With "programs.running"
   * listed, watch "programs.running" for [{ start, program, name,
   * background, memory }]: every program the desktop started that still
   * runs, oldest first. `background` is true once it has shown no window
   * for a few seconds, `program` is the name `apps.open` takes, or null if
   * it was removed, and `memory` is in bytes. The address of its picture is
   * `apps.icon(program)`.
   */
  quit: start => call("programs.quit", { start }),
};

export const background = {
  /**
   * The pictures that can go behind everything: [{ id, name, own, chosen,
   * picture }]. They are the ones that came with the desktop and the
   * person's own, from Pictures/backgrounds in their home. `own` is true
   * for one of theirs, `chosen` for the one that shows now, and `picture`
   * is where a small copy is read, for an <img>. List "background" in
   * app.json.
   */
  list: () => call("background.list"),
  /**
   * Puts a picture behind everything, by the `id` the list gave it, now and
   * at every start. The new one fades in over the old. List
   * "background.change" in app.json.
   */
  set: id => call("background.set", { id }),
  /**
   * Up to five colours that stand out in one of those pictures, by its
   * `id`, the one with the most room in it first: ["#rrggbb"]. A picture
   * with no colour to speak of gives none. Any of them can be the desktop's
   * accent, with look.set. List "background" in app.json.
   */
  colours: id => call("background.colours", { id }),
};

export const look = {
  /**
   * The desktop's look: { theme, accent, themes }. `theme` is the id of the
   * theme the person chose. `accent` is a colour they picked over the
   * theme's own, as "#rrggbb", or null. `themes` is every theme there is:
   * [{ id, name, about, own, chosen, values }], where `own` is true for one
   * of the person's and `values` is every value of the look as that theme
   * has it, by name. Set them on an element and whatever is inside is
   * drawn in that theme:
   *
   *   for (const [name, value] of Object.entries(theme.values)) card.style.setProperty(name, value);
   *
   * List "look" in app.json. Your own page needs none of this to follow the
   * person's theme: link /desktop.css and use its values, such as
   * var(--accent), and it changes with everything else.
   */
  list: () => call("look.list"),
  /**
   * Changes the look for the whole desktop, now and at every start. Give
   * { theme }, an id from the list, or { accent }, a colour as "#rrggbb" or
   * null for the theme's own, or both. List "look.change" in app.json.
   */
  set: change => call("look.set", change),
};

export const sound = {
  /**
   * Changes how loud the sound is, mutes it, or both: `volume` from 0 to 1,
   * `muted` true or false. List "sound.change" in app.json. With "sound"
   * listed, watch "sound" for { volume, muted, output }, or null while
   * there is nothing to play through.
   */
  set: change => call("sound.set", change),
};

export const power = {
  /**
   * Locks the screen ("lock"), locks it and puts the computer to sleep
   * ("sleep"), ends the session and everything open in it ("leave"),
   * restarts the computer ("restart") or switches it off ("off"). The
   * desktop asks nothing first, so ask the person before a choice that
   * closes their programs. It resolves once the system took it, and says
   * why when the system would not. List "power" in app.json.
   */
  do: what => call("power.do", { what }),
};

export const clips = {
  /**
   * Puts one of the things the person copied back on the clipboard, closes
   * this app's window and pastes into the window they were in. `id` is as
   * the list gave it. List "clipboard" in app.json, and watch "clips" for
   * [{ id, kind, text, picture, width, height, time, size }], newest first.
   */
  paste: id => call("clips.paste", { id }),
  /** Takes one of them away for good. */
  forget: id => call("clips.forget", { id }),
};

export const awake = {
  /**
   * Keeps the computer awake, or changes what it does by itself after a
   * time with no keys and no pointer. `on` true keeps it from locking,
   * going dark and sleeping until it is turned off again or the person
   * logs out. `lock`, `screen` and `sleep` are when each happens, as whole
   * minutes in seconds, or 0 for never. Give any of the four. List "awake"
   * in app.json, and watch "awake" for { on, lock, screen, sleep }.
   */
  set: change => call("awake.set", change),
};

export const bluetooth = {
  /**
   * Connects a device by the `id` the watched devices give it, pairing with
   * it first if it never was, and resolves once it is connected. While it
   * pairs, the watched `pairing` may hold a code for the person. It rejects
   * with a "NotFoundError" when the device does not answer, an "AbortError"
   * when the pairing was stopped or the device said no, and a
   * "NotSupportedError" when it offers nothing this computer can use. List
   * "bluetooth.change" in app.json. With "bluetooth" listed, watch
   * "bluetooth" for { on, blocked, searching, name, devices, pairing }, or
   * null on a computer with no Bluetooth. Each device is { id, name, kind,
   * paired, connected, battery, strength }.
   */
  connect: id => call("bluetooth.connect", { id }),
  /** Says yes or no to the code of the pairing under way. */
  answer: yes => call("bluetooth.answer", { yes }),
  /** Lets a connected device go. It stays paired. */
  disconnect: id => call("bluetooth.disconnect", { id }),
  /** Forgets a device and its keys. */
  forget: id => call("bluetooth.forget", { id }),
  /** Turns Bluetooth on or off. */
  set: on => call("bluetooth.set", { on }),
  /** Searches for devices for half a minute. Needs only "bluetooth". */
  search: () => call("bluetooth.search"),
};

// Whether a Super key is down. This engine does not say so on the event
// itself: it names the key "Super" when it goes down and comes up.
let superDown = false;
const isSuper = event => /^(Meta|OS)(Left|Right)$/.test(event.code) || ["Super", "Meta", "OS"].includes(event.key);
const holds = event => isSuper(event) || ["Shift", "Control", "Alt", "AltGraph", "Hyper"].includes(event.key)
  || /^(Shift|Control|Alt)(Left|Right)$/.test(event.code);
if (typeof addEventListener === "function") {
  const held = down => event => { if (isSuper(event)) superDown = down; };
  addEventListener("keydown", held(true), true);
  addEventListener("keyup", held(false), true);
  addEventListener("blur", () => { superDown = false; });
}

export const keys = {
  /**
   * The keys of a keydown event as the calls below take them: { super,
   * ctrl, alt, shift, code }. It is null while only a holding key, such as
   * Shift, has gone down.
   */
  pressed(event) {
    if (holds(event)) return null;
    const held = name => Boolean(event.getModifierState?.(name));
    return {
      super: superDown || event.metaKey || held("Meta") || held("OS") || held("Super"),
      ctrl: event.ctrlKey, alt: event.altKey, shift: event.shiftKey, code: event.code,
    };
  },
  /**
   * The next keys the person presses in this window: what `pressed` gives,
   * or null if they pressed Escape alone, left the window, or pressed
   * nothing for ten seconds. Until then the desktop's shortcuts do not
   * run, so keys that are in use arrive too and `name` can say what uses
   * them. `signal` of an AbortController ends it early. List "keys.change"
   * in app.json.
   */
  next({ signal } = {}) {
    return new Promise(resolve => {
      signal?.addEventListener("abort", () => ended(null), { once: true });
      const ended = pressed => {
        removeEventListener("keydown", heard, true);
        removeEventListener("blur", left);
        clearTimeout(limit);
        call("keys.listen", { on: false }).catch(() => {});
        resolve(pressed);
      };
      const heard = event => {
        const alone = !(event.ctrlKey || event.altKey || event.metaKey || event.shiftKey || superDown);
        if (alone && event.key === "Escape") return ended(null);
        if (alone && event.key === "Tab") return ended(null);
        event.preventDefault();
        event.stopPropagation();
        const pressed = keys.pressed(event);
        if (pressed) ended(pressed);
      };
      const left = () => ended(null);
      const limit = setTimeout(left, 10000);
      addEventListener("keydown", heard, true);
      addEventListener("blur", left);
      // Without this the keys that are free still arrive.
      call("keys.listen", { on: true }).catch(() => {});
    });
  },
  /**
   * How a person reads those keys and what already uses them: { keys,
   * taken }, with `taken` null or { group, does }. It rejects with a
   * TypeError for keys that cannot be a shortcut: the message says why.
   * List "keys" in app.json. With it, watch "keys" for every shortcut:
   * [{ keys, does, group, yours, app, fixed, was }].
   */
  name: pressed => call("keys.name", pressed),
  /**
   * Makes those keys open an installed app or program, by the name
   * apps.list gives it. A shortcut is pressed with Super, or with Ctrl and
   * Alt together. Keys in use reject with an InvalidStateError that names
   * what uses them. List "keys.change" in app.json.
   */
  add: (pressed, app) => call("keys.add", { ...pressed, app }),
  /**
   * Gives the shortcut that has `keys`, as the list gives them, the keys
   * `pressed` instead. It works for the desktop's own shortcuts too: the
   * list then gives `was`, the keys it came with. One with `fixed` cannot
   * be changed. Keys in use reject with an InvalidStateError that names
   * what uses them.
   */
  set: (keys, pressed) => call("keys.set", { ...pressed, keys }),
  /** Gives one of the desktop's shortcuts the keys it came with again. */
  reset: keys => call("keys.reset", { keys }),
  /** Removes one of the person's shortcuts, by its `keys` as the list gives them. */
  remove: keys => call("keys.remove", { keys }),
};

export const wifi = {
  /**
   * Joins a network in range by its name and resolves once it has let this
   * computer in. A known network needs no password. It rejects with a
   * "PasswordError" when to ask the person for the password, or to ask
   * again: the message says which. List "wifi.change" in app.json. With
   * "wifi" listed, watch "wifi" for { on, blocked, state, name, networks,
   * known }, or null on a computer with no Wi-Fi. Each network is { name,
   * strength, security, known, joined, joining }.
   */
  join: (name, password) => call("wifi.join", { name, password }),
  /** Leaves the network in use, and joins nothing until the person does. */
  leave: () => call("wifi.leave"),
  /** Forgets a saved network and its password. */
  forget: name => call("wifi.forget", { name }),
  /** Turns Wi-Fi on or off. */
  set: on => call("wifi.set", { on }),
  /** Listens for networks again. Needs only "wifi". */
  scan: () => call("wifi.scan"),
};

export const displays = {
  /**
   * Sets a monitor: { name } with any of `scale`, `rate`, `x` and `y`, and
   * `brightness` from 0 to 1. Or sets the size of text everywhere: { text },
   * 1 being usual. List "displays.change" in app.json. With "displays"
   * listed, watch "displays" for { monitors, text, keep }, where each
   * monitor says what it is set to and the `scales` and `rates` it offers.
   * A new scale or rate is on trial: `keep` counts the seconds down, and it
   * goes back at 0 unless keep() was called.
   */
  set: change => call("displays.set", change),
  /** Keeps the scale or rate on trial, or with false puts the old one back now. */
  keep: (keep = true) => call("displays.keep", { keep }),
};

export const launcher = {
  /**
   * Shows the launcher, as its key does, or hides it if it is showing.
   * It opens no app: the person picks one. List "launcher" in app.json.
   */
  show: () => call("launcher.show"),
};

export const bar = {
  /**
   * Sets the text on this app's item in the bar, up to 16 characters.
   * Describe the item under "bar" in app.json. The bar draws it.
   */
  set: text => call("bar.set", { text }),
  /**
   * The built-in drawer toggles its reserved strip across workspaces.
   * For the app that is the bar: a click on the item `key`, which is `at`
   * pixels from the left of the screen. It opens the page the item leads
   * to in a card under it, or, for an item that stands for a program, that
   * program. List "bar.items" in app.json, and watch "bar.items" for
   * [{ app, key, name, section, icon, text, opens, menu }].
   */
  open: (key, at) => call("bar.open", { key, at }),
  /**
   * For the app that is the bar: shows the menu of the item `key` in a
   * card under it. An item has one if its app names a page as "menu" under
   * "bar" in app.json. That page watches "bar.pressed" to hear which item
   * it is the menu of: { start } for an item that stands for a program, as
   * "programs.running" names it, and {} for an app's one item.
   */
  menu: (key, at) => call("bar.menu", { key, at }),
};

export const packages = {
  /**
   * The packages that match every word, best first, apps before other
   * packages: [{ package, name, about, maker, version, repo, installed,
   * newer, app, icon }]. List "packages" in app.json.
   */
  search: query => call("packages.search", { query }),
  /** Search rows for up to 40 exact package names, in order. Missing packages are skipped. */
  lookup: names => call("packages.lookup", { names }),
  /** The software on this computer the person would know, in the same shape. */
  installed: () => call("packages.installed"),
  /**
   * One package in full: the same fields with { text, site, license,
   * download, size, packager, built, needs, have, signed }.
   */
  info: name => call("packages.info", { package: name }),
  /**
   * The address of the picture of the app inside a package, for one with
   * `icon`. With `small` it is sized for a row in a list.
   */
  icon: (name, small = false) => `/desktop/icon/${small ? "small/" : ""}${encodeURIComponent(name)}`,
  /**
   * Searches the community's packages, the AUR, which Arch Linux does not
   * check. What is searched for leaves the computer. Up to 30, likeliest
   * first: [{ package, name, about, version, community: true, maintainer,
   * votes, added, changed, flagged, site, page }]. The three times are
   * seconds since 1970. It rejects with NetworkError and the reason when
   * the search cannot be made. List "packages.community" in app.json.
   */
  community: query => call("packages.community", { query }),
  /**
   * Installs a package and what it needs. The desktop says what will change
   * and asks the person for their password, every time. It resolves when
   * the work is done. It rejects with NotAllowedError when the person does
   * not allow it, InvalidStateError when another change is running, and
   * OperationError with the reason when pacman cannot. List
   * "packages.change" in app.json. To show how far it is, watch
   * "packages.progress": { package, work, step, share } while a change
   * runs and null when none does. `step` is one of preparing, asking,
   * needs, downloading, unpacking, building, packing, installing and
   * removing. `asking` means the work waits for the person's password.
   * `share` runs from 0 to 1, or is null where the step cannot tell.
   */
  install: name => call("packages.install", { package: name }),
  /** Removes a package and what came with it that nothing else needs. Asks and rejects as install does. */
  remove: name => call("packages.remove", { package: name }),
  /**
   * Makes a community build on this computer from its recipe and installs
   * it. `name` is a package from `community`. The recipe runs where it
   * cannot see the person's files. The desktop says who keeps it and where
   * it downloads from, and asks for the password once, before the build.
   * With it the tools to build with are installed if any are missing, and
   * the package once it is made. This can take minutes, and
   * "packages.progress" says where it is. It rejects as `install` does. List "packages.change" and
   * "packages.community" in app.json.
   */
  build: name => call("packages.build", { package: name }),
};

/** Closes this app's window. A panel is hidden and stays ready for next time. */
export const closeWindow = () => call("window.close");

/**
 * Says whether this window holds work that is not saved. While it does,
 * closing the tile first fires the window event "leave": ask the person,
 * then call `closeWindow()`, or call this again to stay open. A second
 * close with no word from the page closes the tile, so say `unsaved(true)`
 * again when the person backs out of the question.
 */
export const unsaved = (holds = true) => call("window.unsaved", { unsaved: holds });

export const access = {
  /**
   * "allowed", "denied" or "ask" for something this app's app.json lists.
   * This never asks the person, so an app can decide what to show first.
   */
  state: kind => call("access.state", { kind }).then(reply => reply.state),
  /** Every app with what it asks for. Only for apps that ship with the desktop. */
  list: () => call("access.list"),
  /**
   * Turns an app's access off ("denied") or has the desktop ask again ("ask").
   * It cannot allow anything. Only for apps that ship with the desktop.
   */
  set: (app, kind, state) => call("access.set", { app, kind, state }),
};
