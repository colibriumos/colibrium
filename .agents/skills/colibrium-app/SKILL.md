---
name: colibrium-app
description: Build or debug a Colibrium HTML, CSS and JavaScript app. Use for app.json, background modules, standalone tiles and panels, shared desktop modules, content policy, and choosing a bar popup or sidebar tab.
---

# A Colibrium app

An installed app ships plain web files. Supply `app.json` and a page
(`index.html`), a `backend` module, or both. A tile is the default. A panel floats at a requested
size. A bar item or sidebar tab is an optional addition to either.
The desktop hosts the pages in WebKit and checks access outside the
app. No SDK or build step is required for plain HTML, CSS and JavaScript.

## Which skill next

| Doing | Read |
| --- | --- |
| Layout, colours, controls, icons, motion | colibrium-app-look |
| Calling the desktop, access, reaching a website | colibrium-app-access |
| An item in the top bar, its popup, keeping it fresh | colibrium-bar-item |
| A tab in the right drawer, its web page or native Terminal | colibrium-sidebar |
| Testing, trying it on a computer, releasing, installing | colibrium-app-release |

## The folder

```
focus/
  app.json        what the app is and asks for (required)
  index.html      the page it opens with (optional with a backend)
  app.css         its own styles, if any
  app.js          its script, a module
  timer.js        logic with no DOM, so node can test it
  timer.test.js   node --test timer.test.js
  icon.svg        its picture, if no desktop icon fits
  README.md       for people on GitHub
  LICENSE
```

## app.json

```json
{
  "name": "Focus",
  "icon": "timer",
  "about": "A 25 minute timer for one task at a time",
  "words": ["pomodoro", "timer", "focus", "countdown"],
  "access": ["notifications.send"]
}
```

| Field | Meaning and limits |
| --- | --- |
| `name` | Shown everywhere. 1 to 40 characters. Must not be the name of one of the desktop's own apps (Software, System, Wi-Fi...): install refuses it. |
| `icon` | A name from `assets/icons/lucide.tsv` such as `timer`, or a local SVG or PNG up to 32 KiB. A named icon inherits the theme colour. |
| `about` | One line the launcher shows beside the name. First line only, cut at 100 characters. |
| `words` | What a person might type to find it. At most 16, each at most 30 characters, lower-cased. |
| `kind` | `"settings"` if it sets up the computer. Leave it out otherwise. |
| `surface` | `"tile"` (the default) or `"panel"`. An installed app may use no other: `bar`, `corner`, `sign`, `drawer` and `"under": "bar"` belong to the desktop's own apps and make install fail. |
| `size` | For a panel: `[width, height]` in pixels, each 240 to 2400. Default 880 x 620. |
| `glass` | Default `true`: where the page paints nothing, the desktop behind shows through, blurred. Keep it, and let `/desktop.css` paint the background. |
| `access` | List only the explicit permissions the app uses. See `colibrium-app-access` for the derived permissions and the mapping to calls. |
| `network` | `{ "connect": ["https://api.example.org"] }` lists HTTPS origins. Use dotted host names and an optional port. |
| `bar` | An item in the top bar. See colibrium-bar-item. |
| `backend` | A packaged ES module such as `"backend.js"`. Adds `background.run`. |
| `sidebar` | `{ "opens": "side.html" }` requests a tab with the app name and icon. Keep `index.html` as the standalone page. Use `colibrium-sidebar` for the page and placement grant. |
| `opens` | Kinds of file the app shows, such as `["image/png", "application/pdf"]`. The person opens such a file anywhere and the app starts with it: `files.opened()` from `/desktop.js` gives `{ name, type, size, address }`, or `null` when the app was opened by itself. Only an app that comes with the desktop is handed a file today. An installed app that lists `opens` installs and runs, and `files.opened()` refuses with the reason. Every file of text is the one kind `"text/plain"`, whatever its name ends with. |
| `edits` | Kinds the app writes back, out of those it opens. Only `["text/plain"]` today. `files.opened()` then says `edits: true` for a file the person may write, and `files.save(text)` writes the whole text in its place. It rejects with `InvalidStateError` when something else changed the file since: ask the person, then `files.save(text, { over: true })`. Only for an app that comes with the desktop. `files.pick()` shows the person the system's window to pick a file in, with the kinds under `opens`, and the picked file takes the place of the one the app held: the simplest page then calls `location.reload()`. `files.saveAs(text, { name })` asks them where to save a new file and the app holds that file from then on. Both give null when the person picked nothing, and neither tells the page a folder. They are only for apps that come with the desktop. |
| `styles` | `"inline"` lets scripts write styles (`<style>` elements and `style` attributes), for a library that cannot do without. Scripts stay as tight as before. Only for an app that comes with the desktop: an installed app that says it gets nothing. |
| `again` | `"tell"` dispatches the window event `again` when the visible panel is activated again. Handle it with `window.addEventListener("again", handler)`. |

The desktop derives `network`, `bar.item`, `sidebar.item` and `background.run`
from `network.connect`, `bar`, `sidebar` and `backend`. Leave these
out of the explicit list.

A tile is a window in the tiling layout: the person moves and resizes it,
so it must work from about 320 px wide to a whole 4K screen. A panel
floats in the middle of the screen at the size it asks for.

## A persistent backend

Use `"backend": "backend.js"` for work that must continue when every
view closes. The windowless WebKit context starts on approval and login.
Use standard ES modules, fetch, timers and `/desktop.js`. No Node.js APIs.
Expect timer throttling. Prefer watches to polling. Handle rejection
without prompts. Grants, updates or process failure can restart the
module, so make initialization safe to repeat.

```js
import { storage, events } from "/desktop.js";

events.on("refresh", async () => {
  const stamp = Date.now();
  await storage.set("lastUpdate", stamp);
  await events.emit("updated", stamp);
});
```

This example also needs `"access": ["storage"]`. In each view subscribe
with `events.on("updated", render)`, then load `storage.get("lastUpdate")`.
Send `events.emit("refresh")` when needed. Events are live only. Read the
saved value again after the view becomes visible. See `colibrium-app-access`
for limits. Use `bar.refresh` for periodic bar updates that need no resident
process.

### What a backend may use

A backend has no window, so the person cannot see who is asking. It gets
a short list, whatever else the app was allowed:

| May | With |
| --- | --- |
| fetch from the listed sites | `network.connect` |
| keep the app's data | `storage` |
| tell the app's own views | `events` |
| set the app's bar text | `bar.set` |
| send a notification | `notifications.send` |
| read processor and memory load | `system.stats` |

Every other call that needs access throws `NotAllowedError` in a backend,
and the person gets one notification saying the desktop stopped it. That
covers the clipboard, other apps' notifications, opening or quitting
anything, power, and every `.change` kind. Do those from a view: the
backend sends `events.emit("ask", data)` or a notification, and the view
makes the call when the person has it open. `desktop.describe()` marks
each call with `background: true` or `false`.

## The page

```html
<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Focus</title>
<link rel="stylesheet" href="/desktop.css">
<link rel="stylesheet" href="app.css">
<script type="module" src="/kit.js"></script>
<body>
  <header><h1>Focus</h1></header>
  <main>...</main>
  <script type="module" src="app.js"></script>
</body>
</html>
```

The desktop serves these resources to every app.

| Address | What |
| --- | --- |
| `/desktop.css` | The look: every element styled, every theme value as a CSS variable |
| `/kit.js` | The desktop's elements (`<clbr-app>`, `<clbr-list>`, `<clbr-row>`, `<clbr-icon>`...) and `ask()`, `note()` |
| `/desktop.js` | Every call to the desktop: `import { watch, notify } from "/desktop.js"` |
| `/lit.js` | Lit, to build your own elements: `import { LitElement, html, css } from "/lit.js"` |
| `/icons/<name>.svg` | A bundled Lucide icon |

Check the source matching the target desktop when possible. Use
`src/desktop.js` for calls and payloads, `src/kit.js` for elements and
events, `src/desktop.css` for styles, and `src/access.rs` and
`src/install.rs` for manifest parsing and installation checks.
The framework is embedded in the host binary. Copying app pages alone
cannot update these shared modules.

## Rules every page lives under

The page's Content-Security-Policy is fixed by the desktop:
`default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; font-src 'self'; connect-src 'self' <the sites in app.json>; base-uri 'none'; form-action 'none'; frame-ancestors 'none'`.

| Breaks | Do instead |
| --- | --- |
| `<script>` with code in it, `onclick="..."` | A module file: `<script type="module" src="app.js">`, `addEventListener` |
| `<style>` blocks, `style="..."` in HTML | A CSS file. From JavaScript, `el.style.setProperty("--x", v)` works |
| A CDN script, font or stylesheet | Copy the file into the app's folder, with its license |
| `<img src="https://...">` | Images only from the folder or `data:`. Fetch the bytes from a listed site and turn them into a `data:` address |
| `<iframe>`, `<form action>` | Build it in the page. `<form method="dialog">` and JS handlers work |
| `fetch` to a site not in `network.connect` | List it. The desktop stops it, tells the person, and `fetch` rejects with a `TypeError` |
| Counting on `localStorage` or IndexedDB | The page's session is not kept: assume nothing stored survives the window closing. There is no storage call yet |

Paths: the app's own files are relative (`app.css`, `./timer.js`). The
desktop's are absolute (`/desktop.js`). Never name a file of your own
`desktop.js`, `kit.js`, `desktop.css` or `lit.js` at the top of the folder.

## How long a page lives

| Entry | What to expect |
| --- | --- |
| Tile | Each launch can create another copy. Closing a tile ends its timers. |
| Panel | Reopening usually toggles visibility and preserves the loaded page. |
| Bar popup or menu | Hosted separately from the tile. The host can reuse it after closing. Refresh stale data on return. |
| Bar refresh | Runs unseen for up to 20 seconds at a time. Minimum interval of 60 seconds. |
| Sidebar page | Loaded inside the drawer with separate access checks. Switching tabs destroys the page. Bundled Terminal has a separate native lifetime. |

Share modules between pages and reconstruct current state on entry.
Each view has its own JavaScript state and ephemeral storage.
`watch()` from `/desktop.js` pauses while the document is hidden and
resubscribes on return. A stopped watch needs an explicit retry.

A tile that holds work not yet saved calls `unsaved(true)` from
`/desktop.js`, and `unsaved(false)` once it is saved. While it is
true, closing the tile fires the window event `leave` and the tile
stays: ask the person, then call `closeWindow()`, or `unsaved(true)`
again to stay open. No access is needed. A second close with no word
from the page closes the tile, so never count on it to keep a window.

The whole screen is the person's to give, with Super + F. A page that
calls `requestFullscreen()` fills its own tile and no more, and the
desktop tells the person which key to press. Only a tile of an app that
came with the desktop gets the screen from that call. So do not draw a
"full screen" button: say "Super + F" where it helps.

## Desktop conventions

- Nothing is refused in silence. When the desktop says no, the page shows
  what it could not do and how to fix it, in its own words (see
  colibrium-app-access).
- An app never writes another app's name, icon or description by hand. It
  reads them from `apps.list()` and draws them with `<clbr-mark>`.
- An app never draws its own window frame, title bar or close button:
  the desktop and the person's keys do that.
- Words on screen are short and plain. Name things by what the person
  wants, never by how the code works.

## Common mistakes

- Requesting `"surface": "drawer"` or `"surface": "bar"` in an installed
  app. Use `sidebar.opens` for a tab and `bar.opens` for a popup.
- Hard-coding colours, fonts or corner radii. Seven themes change all of
  them; use the variables (colibrium-app-look).
- Forgetting `/kit.js`. Without it `<clbr-icon name="...">` and the other
  elements stay empty.
- Inline `<script>`: the page loads, and nothing happens.
