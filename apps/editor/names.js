// What a file's name says: the language it is written in, where the
// editor's own list does not know it, and the short form of a long name.
// Nothing here touches the page, so node can test it.

/** Whole names that say the language. */
const NAMES = {
  PKGBUILD: "shell", APKBUILD: "shell", ".bashrc": "shell", ".bash_profile": "shell", ".bash_aliases": "shell",
  ".bash_logout": "shell", ".profile": "shell", ".zshrc": "shell", ".zshenv": "shell", ".zprofile": "shell",
  ".xinitrc": "shell", ".gitconfig": "ini", ".editorconfig": "ini", ".npmrc": "ini", "Cargo.lock": "ini",
  ".babelrc": "json", ".prettierrc": "json", ".eslintrc": "json", "flake.lock": "json",
};

/**
 * Endings the editor's list has no language for, and the one that reads
 * them best. TOML and the files of systemd are close to INI.
 */
const ENDINGS = {
  toml: "ini", conf: "ini", cfg: "ini", desktop: "ini", service: "ini", timer: "ini", socket: "ini",
  mount: "ini", target: "ini", path: "ini", slice: "ini", network: "ini", netdev: "ini", link: "ini",
  json: "json", jsonc: "json", json5: "json", jsonl: "json", ndjson: "json", geojson: "json",
  webmanifest: "json", map: "json", zsh: "shell", fish: "shell", ksh: "shell", install: "shell",
};

/** What a first line of "#!" runs the file with. */
const RUNS = [
  [/\b(?:ba|z|k|da|a)?sh\b|\bfish\b/, "shell"], [/\bpython[\d.]*\b/, "python"], [/\b(?:node|deno|bun)\b/, "javascript"],
  [/\bperl\b/, "perl"], [/\bruby\b/, "ruby"], [/\blua(?:jit)?[\d.]*\b/, "lua"], [/\bphp\b/, "php"],
];

/**
 * The language of a file, from its name and its first line, or null to
 * leave it to the editor's own list of endings.
 */
export function language(name, first = "") {
  if (Object.hasOwn(NAMES, name)) return NAMES[name];
  if (name === ".env" || name.startsWith(".env.")) return "ini";
  const dot = name.lastIndexOf(".");
  // A name that begins with its only dot has no ending: ".bashrc".
  const ending = dot > 0 ? name.slice(dot + 1).toLowerCase() : "";
  if (Object.hasOwn(ENDINGS, ending)) return ENDINGS[ending];
  if (!first.startsWith("#!")) return null;
  // The program is the last word of the path, or the word after "env".
  const words = first.slice(2).trim().split(/\s+/);
  const runs = words[0].endsWith("/env") ? words.slice(1).find(word => !word.startsWith("-")) ?? "" : words[0];
  const program = runs.slice(runs.lastIndexOf("/") + 1);
  return RUNS.find(([run]) => run.test(program))?.[1] ?? null;
}

/** Languages that are read as sentences: their long lines wrap, and no words are offered while typing. */
export const prose = id => ["plaintext", "markdown", "mdx", "restructuredtext"].includes(id);

/** A long name with its middle left out, so that its ending still shows. */
export function short(name, most = 44) {
  const letters = [...name];
  if (letters.length <= most) return name;
  const tail = Math.min(12, Math.floor(most / 3));
  return `${letters.slice(0, most - tail - 1).join("")}…${letters.slice(-tail).join("")}`;
}

/** Whether these bytes begin with the mark some programs put before UTF-8 text. */
export const marked = bytes => bytes[0] === 0xef && bytes[1] === 0xbb && bytes[2] === 0xbf;
