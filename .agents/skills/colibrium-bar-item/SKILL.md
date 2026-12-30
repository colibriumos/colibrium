---
name: colibrium-bar-item
description: Add or debug a Colibrium top bar item, anchored popup, right-click menu or background refresh page using app.json and bar.set. Use colibrium-sidebar for tabs in the right drawer.
---

# An item in the bar

Describe a normal item under `"bar"` in `app.json`. The desktop draws
its icon and up to 16 characters. App code runs in separate pages. A press opens a page of
the app in a card under the item when `bar.opens` is set. Keep
`index.html` for the standalone app. A `sidebar.opens` page belongs to
the drawer and has an independent placement permission.

```json
{
  "name": "Weather",
  "icon": "cloud-sun",
  "access": [],
  "network": { "connect": ["https://api.open-meteo.com"] },
  "bar": {
    "section": "right",
    "icon": "cloud-sun",
    "text": "Weather",
    "opens": "popup.html",
    "size": [380, 420],
    "refresh": { "page": "refresh.html", "every": 900 }
  }
}
```

| Field | Meaning |
| --- | --- |
| `section` | `"left"`, `"center"` or `"right"` (default) |
| `icon` | A Lucide name or a file of the app's (`"icon.svg"`) |
| `text` | What the item says until the app sets it. Default: the app's name. `""` shows only the icon. |
| `opens` | The page shown in the card under the item at a press. Without it a press does nothing. |
| `size` | The most the card may be, `[width, height]`, each 240 to 2400. Default 380 x 420. The card is as tall as its content up to that. |
| `menu` | A page shown in a card at a right press, for a few actions |
| `refresh` | `{ "page": "refresh.html", "every": 900 }` loads a hidden page. Seconds are clamped to 60–86400 with a default of 900. |

Use packaged page paths and icon names of at most 100 bytes.
The built-in drawer button toggles a reserved strip across workspaces.
An installed app gets a drawer tab through `sidebar.opens`. It cannot
use `surface: "drawer"`. Each surface uses the same site declarations.

Describing `"bar"` adds the access `bar.item` to what the card asks. Do
not list it in `"access"`.

## Setting the item

```js
import { access, bar } from "/desktop.js";
import { note } from "/kit.js";

try {
  if (await access.state("bar.item") === "allowed") await bar.set("12 min");
} catch (error) {
  note(error.message);
}
```

`bar.set(text)` takes up to 16 characters. Any page of the app may call
it, including a permitted sidebar page. `bar.set("")` goes back to the
`text` in `app.json`. The text stays after every page of the app closed,
and is gone at logout. There is no event when a tile closes, so a tile
that set a changing text (a countdown) sets it right again each time it
opens.

An icon file of the app's own must be an SVG or PNG of at most 32 KiB.

A refresh page cannot present an access card. The desktop reports
blocked access once until the item updates successfully. Handle other
failures in the app, for example by showing stale data in its popup.

## Separate pages

The tile, popup, menu and refresh page have separate JavaScript state.
The desktop can host multiple popups in the same host process. Share
logic in a module and read current state on each page.

```
weather.js     reading() fetches, sets the bar item, returns the figures
app.js         tile: import { show } from "./weather.js"
popup.html     the card: can load the same app.js, styled smaller
refresh.js     unseen: await reading(); closeWindow();
```

The refresh page has no body worth drawing. It does its one job, then
closes itself:

```html
<!doctype html>
<meta charset="utf-8">
<title>Weather</title>
<script type="module" src="refresh.js"></script>
```

```js
import { closeWindow } from "/desktop.js";
import { reading } from "./weather.js";

try {
  await reading();
} finally {
  await closeWindow();
}
```

Choose `every` from how fast the value changes. The host ends a refresh
after 20 seconds. Avoid long retries and permission prompts in this page.

## The popup

The card is a page of its own. Mark its `<main>` so the desktop's
stylesheet draws it as a card, with a summary on top:

```html
<link rel="stylesheet" href="/desktop.css">
<script type="module" src="/kit.js"></script>
<main class="clbr-popup">
  <header class="clbr-summary">
    <span class="clbr-symbol" aria-hidden="true"><clbr-icon name="cloud-sun"></clbr-icon></span>
    <div><h1>Weather</h1><p id="place"></p></div>
  </header>
  <clbr-list label="Now">
    <clbr-row label="Wind" id="wind"></clbr-row>
  </clbr-list>
  <p class="trouble" id="trouble" role="alert" hidden></p>
</main>
<script type="module" src="popup.js"></script>
```

The host styles and animates the card. Set `--panel-width` on
`main.clbr-popup` if its default 22rem is unsuitable. The manifest
sets the maximum. Keep overflow inside `main`.

A closed popup may remain loaded for 60 seconds. The host marks the
root with `data-away` while the popup is away. Use this for work that
should pause even if document visibility stays unchanged. For example,
with `show` and `pause` defined by the app, follow `apps/calendar/app.js`.

```js
const root = document.documentElement;
function sync() {
  if (root.hasAttribute("data-away")) pause();
  else show();
}
new MutationObserver(sync).observe(root, { attributeFilter: ["data-away"] });
sync();
```

For right-click actions, set `bar.menu` to a second HTML file and use
`<main class="clbr-popup clbr-menu">`. See `apps/running/menu.html`.

## Program items

An app may set `"each": "program"` inside `bar` and request
`programs.running`. The bar then draws one item per eligible background
program. Clicking opens that program. The menu watches `bar.pressed`
for `{ start }`. See `apps/running`. A normal item's menu receives `{}`.

## Limits

- The refresh page runs at most once a minute. For a live countdown,
  update the item from an open page and correct stale text on return.
- A normal app has one item showing an icon and text. The desktop owns
  its rendering.

## Common mistakes

- Expecting the popup to see the tile's variables. It cannot.
- A refresh page that never calls `closeWindow()`.
- Writing `"surface": "bar"` or `"sign"`: those are the desktop's own and
  make install fail. An installed app's widget is this item.
- Text longer than 16 characters: it is cut short. Write it to fit.
