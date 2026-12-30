// What an agent may ask the desktop to do through the Assistant.
//
// Each tool takes only the fields it names and checks each one, so nothing
// else an agent sends reaches the desktop. A tool with `change` waits for
// the person's answer in the chat before it runs. `says` is the line the
// person reads there: it is made from what the desktop knows, such as the
// name of a theme, and never from words the agent chose.
//
// `desk` is /desktop.js with value(name), which reads a watched value once.
// The desktop still checks every call against app.json and the person's
// answers, as it does for any app.

const fail = text => { throw new Error(text); };
const plain = value => value !== null && typeof value === "object" && !Array.isArray(value);
const word = (value, what, most = 120) =>
  typeof value === "string" && value && value.length <= most && !/[\u0000-\u001f\u007f]/.test(value)
    ? value : fail("Expected " + what + ".");
const share = (value, what) =>
  typeof value === "number" && value >= 0 && value <= 1 ? value : fail("Expected " + what + " from 0 to 1.");
const flag = (value, what) => typeof value === "boolean" ? value : fail("Expected " + what + " as true or false.");
const given = (input, names) => names.filter(name => input[name] !== undefined);
const percent = value => Math.round(value * 100) + "%";
const quote = text => "“" + String(text).slice(0, 80) + "”";

function minutes(seconds) {
  const count = seconds / 60;
  if (count % 60 === 0) return count / 60 + (count === 60 ? " hour" : " hours");
  return count + (count === 1 ? " minute" : " minutes");
}
const time = (value, what) =>
  Number.isInteger(value) && (value === 0 || (value >= 60 && value <= 86400 && value % 60 === 0))
    ? value : fail("Expected " + what + " as whole minutes in seconds, from 60 to 86400, or 0 for never.");

const none = { type: "object", properties: {}, additionalProperties: false };
const held = {
  super: { type: "boolean", description: "Held with Super." },
  ctrl: { type: "boolean", description: "Held with Ctrl." },
  alt: { type: "boolean", description: "Held with Alt." },
  shift: { type: "boolean", description: "Held with Shift." },
  code: { type: "string", description: "The key by its place, as a keydown event names it: \"KeyE\", \"Digit4\", \"F5\"." },
};
const shortcut = { type: "string", description: "The keys as shortcuts_list gives them, such as \"Super + E\"." };

function pressed(input) {
  const keys = { code: word(input.code, "`code`, such as \"KeyE\"", 40) };
  for (const name of ["super", "ctrl", "alt", "shift"]) {
    keys[name] = input[name] === undefined ? false : flag(input[name], "`" + name + "`");
  }
  return keys;
}

async function named(list, id, what) {
  const found = (await list).find(each => each.id === id || each.app === id);
  return found || fail("There is no such " + what + ". Read the list first.");
}

const tools = [
  {
    name: "theme_list", title: "Read the themes",
    description: "The desktop's look: the theme in use, the accent colour picked over the theme's own (or null), and every theme with its id, name and what it is like.",
    inputSchema: none,
    read: () => ({}),
    async run(input, desk) {
      const { theme, accent, themes } = await desk.look.list();
      return { theme, accent, themes: themes.map(({ id, name, about, own }) => ({ id, name, about, own })) };
    },
  },
  {
    name: "theme_set", title: "Change the look", change: true,
    description: "Changes the theme, the accent colour, or both, for the whole desktop. `theme` is an id from theme_list. `accent` is \"#rrggbb\", or null for the theme's own colour.",
    inputSchema: {
      type: "object", additionalProperties: false,
      properties: {
        theme: { type: "string", description: "A theme's id from theme_list." },
        accent: { type: ["string", "null"], description: "\"#rrggbb\", or null for the theme's own." },
      },
    },
    read(input) {
      const change = {};
      if (input.theme !== undefined) change.theme = word(input.theme, "`theme` as an id from theme_list");
      if (input.accent !== undefined) {
        change.accent = input.accent === null || /^#[0-9a-f]{6}$/i.test(input.accent)
          ? input.accent : fail("Expected `accent` as \"#rrggbb\" or null.");
      }
      return Object.keys(change).length ? change : fail("Give `theme`, `accent` or both.");
    },
    async says(input, desk) {
      const lines = [];
      if (input.theme) {
        const theme = await named(desk.look.list().then(look => look.themes), input.theme, "theme");
        lines.push("change the theme to " + quote(theme.name));
      }
      if (input.accent) lines.push("change the accent colour to " + input.accent.toLowerCase());
      if (input.accent === null) lines.push("use the theme’s own accent colour");
      return lines.join(" and ");
    },
    run: (input, desk) => desk.look.set(input),
  },
  {
    name: "background_list", title: "Read the background pictures",
    description: "The pictures that can go behind everything: each with its id and name, whether it is the person's own, and which one is chosen now.",
    inputSchema: none,
    read: () => ({}),
    run: async (input, desk) =>
      (await desk.background.list()).map(({ id, name, own, chosen }) => ({ id, name, own, chosen })),
  },
  {
    name: "background_colours", title: "Read the colours of a background picture",
    description: "Up to five colours that stand out in one background picture, the one with the most room first. Any of them can be the accent, with theme_set.",
    inputSchema: {
      type: "object", additionalProperties: false, required: ["id"],
      properties: { id: { type: "string", description: "A picture's id from background_list." } },
    },
    read: input => ({ id: word(input.id, "`id` from background_list") }),
    run: (input, desk) => desk.background.colours(input.id),
  },
  {
    name: "background_set", title: "Change the background picture", change: true,
    description: "Puts one of the listed pictures behind everything, now and at every start.",
    inputSchema: {
      type: "object", additionalProperties: false, required: ["id"],
      properties: { id: { type: "string", description: "A picture's id from background_list." } },
    },
    read: input => ({ id: word(input.id, "`id` from background_list") }),
    says: async (input, desk) =>
      "change the background picture to " + quote((await named(desk.background.list(), input.id, "picture")).name),
    run: (input, desk) => desk.background.set(input.id),
  },
  {
    name: "sound_get", title: "Read the volume",
    description: "The sound of this computer: { volume, muted, output }, the volume from 0 to 1. Null when there is nothing to play through.",
    inputSchema: none,
    read: () => ({}),
    run: (input, desk) => desk.value("sound"),
  },
  {
    name: "sound_set", title: "Change the volume", change: true,
    description: "Sets how loud the sound is, mutes or unmutes it, or both.",
    inputSchema: {
      type: "object", additionalProperties: false,
      properties: {
        volume: { type: "number", minimum: 0, maximum: 1, description: "From 0 to 1." },
        muted: { type: "boolean" },
      },
    },
    read(input) {
      const change = {};
      if (input.volume !== undefined) change.volume = share(input.volume, "`volume`");
      if (input.muted !== undefined) change.muted = flag(input.muted, "`muted`");
      return Object.keys(change).length ? change : fail("Give `volume`, `muted` or both.");
    },
    says(input) {
      const lines = [];
      if (input.volume !== undefined) lines.push("set the volume to " + percent(input.volume));
      if (input.muted !== undefined) lines.push(input.muted ? "mute the sound" : "unmute the sound");
      return lines.join(" and ");
    },
    run: (input, desk) => desk.sound.set(input),
  },
  {
    name: "displays_get", title: "Read the monitors",
    description: "The size of text everywhere (1 is usual) and each monitor: its name, title, size, rate, scale and brightness from 0 to 1.",
    inputSchema: none,
    read: () => ({}),
    async run(input, desk) {
      const { text, monitors } = await desk.value("displays");
      return {
        text,
        monitors: (monitors || []).map(({ name, title, width, height, rate, scale, brightness }) =>
          ({ name, title, width, height, rate, scale, brightness })),
      };
    },
  },
  {
    name: "display_set", title: "Change the text size or a monitor’s brightness", change: true,
    description: "Sets the size of text everywhere with `text` (1 is usual), or the brightness of one monitor with `monitor` and `brightness`. Scale, rate and position are changed by the person in Display.",
    inputSchema: {
      type: "object", additionalProperties: false,
      properties: {
        text: { type: "number", minimum: 0.8, maximum: 1.5, description: "The size of text everywhere. 1 is usual." },
        monitor: { type: "string", description: "A monitor's name from displays_get." },
        brightness: { type: "number", minimum: 0, maximum: 1 },
      },
    },
    read(input) {
      const sizes = input.text !== undefined, lights = input.monitor !== undefined || input.brightness !== undefined;
      if (sizes === lights) fail("Give `text`, or `monitor` with `brightness`.");
      if (sizes) {
        return typeof input.text === "number" && input.text >= 0.8 && input.text <= 1.5
          ? { text: input.text } : fail("Expected `text` from 0.8 to 1.5.");
      }
      return { name: word(input.monitor, "`monitor` as a name from displays_get"), brightness: share(input.brightness, "`brightness`") };
    },
    async says(input, desk) {
      if (input.text !== undefined) return "set the size of text everywhere to " + percent(input.text);
      const { monitors } = await desk.value("displays");
      const monitor = (monitors || []).find(each => each.name === input.name) || fail("There is no such monitor. Read the list first.");
      return "set the brightness of " + quote(monitor.title || monitor.name) + " to " + percent(input.brightness);
    },
    run: (input, desk) => desk.displays.set(input),
  },
  {
    name: "shortcuts_list", title: "Read the keyboard shortcuts",
    description: "Every keyboard shortcut: its keys as a person reads them, what it does, whether it is the person's own (`yours`), the app it opens, and whether it is `fixed`.",
    inputSchema: none,
    read: () => ({}),
    run: async (input, desk) =>
      (await desk.value("keys")).map(({ keys, does, yours, app, fixed }) => ({ keys, does, yours, app, fixed })),
  },
  {
    name: "shortcut_add", title: "Add a keyboard shortcut", change: true,
    description: "Makes keys open an installed app or program. A shortcut is pressed with Super, or with Ctrl and Alt together. `app` is as apps_list names it. Keys in use are refused.",
    inputSchema: {
      type: "object", additionalProperties: false, required: ["code", "app"],
      properties: { ...held, app: { type: "string", description: "The `app` of an entry in apps_list." } },
    },
    read: input => ({ ...pressed(input), app: word(input.app, "`app` as apps_list names it") }),
    async says({ app, ...keys }, desk) {
      const opens = await named(desk.apps.list(), app, "app");
      const name = await desk.keys.name(keys);
      if (name.taken) fail("Those keys are in use: " + String(name.taken.does).slice(0, 120) + ".");
      return "make " + name.keys + " open " + quote(opens.name);
    },
    run: ({ app, ...keys }, desk) => desk.keys.add(keys, app),
  },
  {
    name: "shortcut_remove", title: "Remove a keyboard shortcut", change: true,
    description: "Removes one of the person's own shortcuts. The desktop's own cannot be removed.",
    inputSchema: { type: "object", additionalProperties: false, required: ["keys"], properties: { keys: shortcut } },
    read: input => ({ keys: word(input.keys, "`keys` as shortcuts_list gives them", 60) }),
    async says(input, desk) {
      const all = await desk.value("keys");
      const one = all.find(each => each.keys === input.keys) || fail("There is no such shortcut. Read the list first.");
      return "remove the shortcut " + one.keys + " (" + String(one.does).slice(0, 80) + ")";
    },
    run: (input, desk) => desk.keys.remove(input.keys),
  },
  {
    name: "shortcut_reset", title: "Put a shortcut’s own keys back", change: true,
    description: "Gives one of the desktop's shortcuts the keys it came with again.",
    inputSchema: { type: "object", additionalProperties: false, required: ["keys"], properties: { keys: shortcut } },
    read: input => ({ keys: word(input.keys, "`keys` as shortcuts_list gives them", 60) }),
    async says(input, desk) {
      const all = await desk.value("keys");
      const one = all.find(each => each.keys === input.keys) || fail("There is no such shortcut. Read the list first.");
      return "give " + quote(one.does) + " the keys it came with, in place of " + one.keys;
    },
    run: (input, desk) => desk.keys.reset(input.keys),
  },
  {
    name: "apps_list", title: "Read the installed apps",
    description: "The installed apps and programs: each with `app` (the name the other tools take), its name, what it is for, and `program` for one that is not the desktop's own. `find` keeps those that mention a word. At most 200 are given.",
    inputSchema: {
      type: "object", additionalProperties: false,
      properties: { find: { type: "string", description: "A word to look for in the name or what it is for." } },
    },
    read: input => input.find === undefined ? {} : { find: word(input.find, "`find` as a word", 60) },
    async run(input, desk) {
      const typed = (input.find || "").toLowerCase();
      const about = each => [each.name, each.about, ...(each.words || [])].join(" ").toLowerCase();
      return (await desk.apps.list())
        .filter(each => !typed || about(each).includes(typed))
        .slice(0, 200)
        .map(({ app, name, about, kind, program }) => ({ app, name, about, kind, program: Boolean(program) }));
    },
  },
  {
    name: "app_open", title: "Open an app", change: true,
    description: "Opens an installed app or program, by `app` as apps_list names it.",
    inputSchema: {
      type: "object", additionalProperties: false, required: ["app"],
      properties: { app: { type: "string", description: "The `app` of an entry in apps_list." } },
    },
    read: input => ({ app: word(input.app, "`app` as apps_list names it") }),
    says: async (input, desk) => "open " + quote((await named(desk.apps.list(), input.app, "app")).name),
    run: (input, desk) => desk.apps.open(input.app),
  },
  {
    name: "awake_get", title: "Read when the computer locks and sleeps",
    description: "What the computer does by itself with no keys and no pointer: { on, lock, screen, sleep }. `on` true keeps it awake. The three times are in seconds, and 0 is never.",
    inputSchema: none,
    read: () => ({}),
    run: (input, desk) => desk.value("awake"),
  },
  {
    name: "awake_set", title: "Change when the computer locks and sleeps", change: true,
    description: "Keeps the computer awake with `on`, or sets after how long it locks, turns the screen off and sleeps. A time is whole minutes in seconds, from 60 to 86400, or 0 for never.",
    inputSchema: {
      type: "object", additionalProperties: false,
      properties: {
        on: { type: "boolean", description: "True keeps it from locking, going dark and sleeping." },
        lock: { type: "integer" }, screen: { type: "integer" }, sleep: { type: "integer" },
      },
    },
    read(input) {
      const change = {};
      if (input.on !== undefined) change.on = flag(input.on, "`on`");
      for (const name of given(input, ["lock", "screen", "sleep"])) change[name] = time(input[name], "`" + name + "`");
      return Object.keys(change).length ? change : fail("Give `on`, `lock`, `screen` or `sleep`.");
    },
    says(input) {
      const lines = [];
      if (input.on !== undefined) lines.push(input.on ? "keep the computer awake" : "stop keeping the computer awake");
      const does = { lock: "lock", screen: "turn the screen off", sleep: "sleep" };
      for (const name of given(input, ["lock", "screen", "sleep"])) {
        lines.push(input[name] ? does[name] + " after " + minutes(input[name]) : "never " + does[name] + " by itself");
      }
      return lines.join(" and ");
    },
    run: (input, desk) => desk.awake.set(input),
  },
  {
    name: "system_stats", title: "Read how busy the computer is",
    description: "How busy this computer is: { cpu: { threads, load }, memory: { total, available } }. Load runs from 0 to 1 and memory is in bytes.",
    inputSchema: none,
    read: () => ({}),
    run: (input, desk) => desk.system.stats(),
  },
];

/** The tools as an agent is told of them: [{ name, description, inputSchema, change }]. */
export const listed = tools.map(({ name, description, inputSchema, change }) =>
  ({ name, description, inputSchema, change: Boolean(change) }));

/**
 * One call an agent asked for, checked: { title, change, says(desk), run(desk) }.
 * `title` names the tool for the person. `says` gives the exact change, in
 * the desktop's own words, and rejects when there is nothing of that name.
 * Throws an Error that says what was wrong with the call.
 */
export function plan(name, input) {
  const tool = tools.find(each => each.name === name) || fail("The desktop has no such tool.");
  const checked = tool.read(plain(input) ? input : {});
  const upper = text => text.charAt(0).toUpperCase() + text.slice(1);
  return {
    title: tool.title,
    change: Boolean(tool.change),
    says: async desk => tool.says ? upper(await tool.says(checked, desk)) : tool.title,
    run: desk => tool.run(checked, desk),
  };
}
