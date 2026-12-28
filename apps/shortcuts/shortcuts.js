// What Shortcuts makes of the list the desktop gives: [{ keys, does, group, yours, app }].

/** Whether a shortcut has every word of what was typed, in what it does, its keys or its group. */
export function matches(shortcut, typed) {
  const where = `${shortcut.does} ${shortcut.keys} ${shortcut.group}`.toLowerCase();
  return typed.toLowerCase().split(/\s+/).filter(Boolean).every(word => where.includes(word));
}

/** Keys as typed in a hurry: "super+s", "Super S" and "Super + S" are the same. */
const keyed = text => text.toLowerCase().split(/[\s+]+/).filter(Boolean).join(" ");

/**
 * The shortcuts that match, in their groups, in the order the groups first
 * come. The person's group is always first, and shown even when empty
 * unless something is typed. When what was typed is the keys of a shortcut,
 * only shortcuts with those keys match.
 */
export function grouped(shortcuts, typed = "") {
  const groups = new Map(typed.trim() ? [] : [["Yours", []]]);
  const exact = shortcuts.filter(shortcut => keyed(shortcut.keys) === keyed(typed));
  for (const shortcut of exact.length ? exact : shortcuts) {
    if (!exact.length && !matches(shortcut, typed)) continue;
    if (!groups.has(shortcut.group)) groups.set(shortcut.group, []);
    groups.get(shortcut.group).push(shortcut);
  }
  return [...groups].map(([group, rows]) => ({ group, rows }));
}

/** The apps that match what was typed, by name, the ones that start with it first. */
export function found(apps, typed) {
  const want = typed.trim().toLowerCase();
  const named = apps.filter(app => app.name.toLowerCase().includes(want));
  const first = app => app.name.toLowerCase().startsWith(want) ? 0 : 1;
  return named.sort((a, b) => first(a) - first(b) || a.name.localeCompare(b.name));
}

/** What is said under keys the person pressed: free, or which shortcut holds them. */
export const standing = named => named.taken
  ? { free: false, text: named.taken.does ? `In use by “${named.taken.does}”, under ${named.taken.group}.` : "Already in use." }
  : { free: true, text: "Free to use." };

/** What the box with a shortcut's keys says when the pointer rests on it. */
export const hint = shortcut => shortcut.fixed ? "These keys cannot be changed here"
  : shortcut.was ? `Press to give it other keys. The desktop's own: ${shortcut.was}`
  : "Press to give it other keys";
