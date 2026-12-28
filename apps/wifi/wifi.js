// What the item in the bar, the popup and the tile all say about Wi-Fi.
// `wifi` is what the desktop gives: null on a computer with no Wi-Fi.

/** A few characters for the bar. Joined, the icon alone says enough. */
export const short = wifi =>
  !wifi ? "No Wi-Fi" : !wifi.on ? "Off" : wifi.state === "joined" ? "" : wifi.state === "joining" ? "Joining" : "Not joined";

/** One line under the switch. */
export const status = wifi =>
  !wifi ? "This computer has no Wi-Fi"
    : wifi.blocked ? "Switched off on the computer itself"
    : !wifi.on ? "Off"
    : wifi.state === "joined" ? `On ${wifi.name}`
    : wifi.state === "joining" ? `Joining ${wifi.name ?? "a network"}…`
    : "Not joined to a network";

/** How many of four bars a strength from 0 to 1 lights. */
export const bars = strength => strength >= .75 ? 4 : strength >= .5 ? 3 : strength >= .25 ? 2 : 1;

/** A short word at the end of a network's row, and how it is coloured. */
export function standing(network, busy) {
  if (network.joined) return ["Connected", "good"];
  if (network.joining || busy === network.name) return ["Joining…", ""];
  if (network.security === "enterprise" || network.security === "wep") return ["Not supported", ""];
  if (network.known) return ["Saved", ""];
  if (network.security === "open") return ["Open", "warn"];
  return ["", ""];
}

/** Whether the desktop can join it at all. */
export const joinable = network => network.security === "open" || network.security === "password";
