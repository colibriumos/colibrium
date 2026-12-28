// The desktop loads this page every five minutes, unseen, so the item in
// the bar says so when Wi-Fi is off or has no network, with the app closed.
import { bar, closeWindow, watch } from "/desktop.js";
import { short } from "./wifi.js";

const done = () => closeWindow();
watch("wifi", now => bar.set(short(now)).catch(() => {}).then(done), done);
