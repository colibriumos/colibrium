// What the Power pages say, apart from drawing it.

/**
 * The five things the menu offers, in the order it shows them. `icon` is
 * one of the desktop's. A choice with `sure` is asked twice: the first
 * press changes the row to those words, and the second does it.
 */
export const CHOICES = [
  { value: "lock", label: "Lock", icon: "lock" },
  { value: "sleep", label: "Sleep", icon: "moon" },
  { value: "leave", label: "Log out", icon: "log-out", sure: "Log out now", lost: "Everything open is closed." },
  { value: "restart", label: "Restart", icon: "rotate-cw", sure: "Restart now", lost: "Anything not saved is lost." },
  { value: "off", label: "Shut down", icon: "power", sure: "Shut down now", lost: "Anything not saved is lost." },
];

/**
 * What a press on `value` leads to, when `asked` is the choice the person
 * was last asked about: { do } to do it now, or { ask } to ask first.
 */
export function press(value, asked) {
  const choice = CHOICES.find(each => each.value === value);
  if (!choice) return {};
  return !choice.sure || asked === value ? { do: value } : { ask: value };
}

/**
 * The three things the computer does by itself when nobody is there, with
 * the times a person can pick for each, in seconds. Nought is never.
 */
export const TIMES = [
  { name: "lock", label: "Lock the screen", choices: [60, 120, 300, 600, 900, 1800, 0] },
  { name: "screen", label: "Turn the screen off", choices: [120, 300, 600, 900, 1800, 3600, 0] },
  { name: "sleep", label: "Sleep", choices: [900, 1800, 3600, 7200, 10800, 0] },
];

/** A time in words: "After 5 minutes", "After 1 hour", "Never". */
export function after(seconds) {
  if (!seconds) return "Never";
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return `After ${minutes} ${minutes === 1 ? "minute" : "minutes"}`;
  const hours = minutes / 60;
  return Number.isInteger(hours) ? `After ${hours} ${hours === 1 ? "hour" : "hours"}` : `After ${minutes} minutes`;
}

/** The times to offer for one thing: its own, and the one that holds now if it is another. */
export function offered({ choices }, now) {
  if (choices.includes(now)) return choices;
  return [...choices.filter(each => each !== 0), now].sort((a, b) => a - b).concat(0);
}

/** The words a row shows: the question once it was asked, the name before. */
export function words({ value, label, sure, lost }, asked) {
  return asked === value ? { label: sure, detail: lost } : { label, detail: undefined };
}
