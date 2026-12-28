// What the popup and the tile both say about Bluetooth. `bluetooth` is
// what the desktop gives: null on a computer with no Bluetooth.

/** One line under the switch. */
export function status(bluetooth) {
  if (!bluetooth) return "This computer has no Bluetooth";
  if (bluetooth.blocked) return "Switched off on the computer itself";
  if (!bluetooth.on) return "Off";
  const connected = bluetooth.devices.filter(device => device.connected);
  if (connected.length === 1) return `Connected to ${connected[0].name}`;
  if (connected.length) return `${connected.length} devices connected`;
  return bluetooth.name ? `Seen by others as ${bluetooth.name}` : "On";
}

/** The devices in two lists: the person's own, and what a search heard. */
export const split = devices => ({
  mine: devices.filter(device => device.paired || device.connected),
  nearby: devices.filter(device => !device.paired && !device.connected),
});

/** A short word at the end of a device's row while it is worked on. `busy` is the id being connected. */
export const standing = (device, busy) =>
  busy !== device.id ? "" : device.paired ? "Connecting…" : "Pairing…";

/** What is under a device's name: that it is connected, and its battery when it says. */
export function detail(device) {
  const battery = device.battery == null ? "" : `${Math.round(device.battery * 100)}%`;
  if (device.connected) return battery ? `Connected · ${battery}` : "Connected";
  return battery ? `Battery ${battery}` : "";
}

/** A code of six digits in two halves, as a person reads it. */
export const spaced = code => /^\d{6}$/.test(code) ? `${code.slice(0, 3)} ${code.slice(3)}` : code;

/** What the person is asked about a code, and what the yes is called. */
export const question = pairing => pairing.how === "confirm"
  ? { text: `Check that ${pairing.name} shows the same code.`, yes: "It matches", no: "It is different" }
  : { text: `Type this code on ${pairing.name}, then press Enter there.`, yes: "", no: "Cancel" };
