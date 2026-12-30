---
name: colibrium-sidebar
description: Build or debug a Colibrium sidebar tab declared in app.json, including drawer placement, sidebar.item permission, web page lifetime, and the trusted native Terminal. Use for content inside the resizable right drawer.
---

# Sidebar tabs

## Choose the right entry point

- For an installed app, add `sidebar.opens` to its manifest. Keep its
  standalone `index.html` unless using a backend without a window. An optional
  `bar` entry can coexist with the tab. Its popup is a separate page.
- For a desktop component, read the host section below. The desktop owns
  the drawer surface, tab strip, resize grip, focus routing and reserved
  screen space. An app supplies only the content below the tabs.
- For a popup anchored under a top bar icon, use `colibrium-bar-item`.

## An installed app

A minimal example uses four files plus the app's existing `index.html`.
For a standalone smoke test, copy `side.html` to `index.html`. For a full
tile, follow `colibrium-app` and share the module where the markup fits.

**app.json**

```json
{
  "name": "CPU Meter",
  "icon": "activity",
  "access": ["system.stats"],
  "sidebar": { "opens": "side.html" }
}
```

The tab uses the top-level name and icon. Prefer a bundled Lucide name.
A local SVG or PNG may be at most 32 KiB. The `sidebar` object must
contain exactly one field, `opens`. Use a packaged relative path ending in
`.html`. Each segment must start with an ASCII letter, digit, underscore
or hyphen. Later characters may also be dots. Avoid empty segments,
leading slashes, query strings and fragments. The drawer's network helper checks the tab's own app ID, network grant
and declared HTTPS origins. Its backend can keep syncing while the tab is closed.
Use declared HTTPS origins and the standard desktop APIs.

**side.html**

```html
<!doctype html>
<html lang="en">
<meta charset="utf-8">
<title>CPU Meter</title>
<link rel="stylesheet" href="/desktop.css">
<link rel="stylesheet" href="side.css">
<main>
  <clbr-list label="Processor">
    <clbr-row id="load" label="CPU load" state="…"></clbr-row>
  </clbr-list>
  <p id="problem" role="alert" hidden></p>
  <button id="retry" hidden>Try again</button>
</main>
<script type="module" src="side.js"></script>
</html>
```

**side.css**

```css
html, body, body > main { background: none; }
body > main { padding: var(--space-1); }
#problem { color: var(--danger); overflow-wrap: anywhere; }
```

**side.js**

```js
import "/kit.js";
import { watch } from "/desktop.js";

const load = document.querySelector("#load");
const problem = document.querySelector("#problem");
const retry = document.querySelector("#retry");

function start() {
  problem.hidden = retry.hidden = true;
  load.setAttribute("state", "…");
  watch("system.stats", ({ cpu }) => {
    load.setAttribute("state", Math.round(cpu.load * 100) + "%");
  }, error => {
    load.removeAttribute("state");
    problem.textContent = error.message;
    problem.hidden = retry.hidden = false;
  });
}
retry.addEventListener("click", start);
start();
```

## Lifetime and access

- The manifest derives `sidebar.item`. An installed tab appears only
  when allowed. For an unanswered placement request, open the standalone
  app to get the access card. For a denial, use System → Access to reset
  the answer, then open the app. Never write the grant file from a page.
- Revoking placement immediately removes the tab and closes its page.
  Revoking `system.stats` instead leaves the tab available. The example
  clears the reading and offers retry after the watch stops.
- Each visit creates a WebKit view with its own app identity and access
  checks. Selecting a different tab releases that view. Rebuild from
  current state on entry. Hiding the entire drawer can keep a page
  alive temporarily. Use `watch` for current values. Do not rely on
  storage, timers, or a direct connection to the standalone window.
- The host handles F6 to return to the tab strip. Use native controls
  with accessible names inside the page. `closeWindow()` has no drawer
  close handler in an embedded page.

## Desktop host work

Only change this layer when working on Colibrium itself.

- `apps/drawer` owns Notifications and the tab strip. `apps/assistant`
  is a bundled web tab with no launcher page. Installed apps need
  `index.html` or a valid `backend` module.
- Only the shipped Assistant keeps its web view across tab switches.
  Its private channel in `src/assistant.rs` runs `scripts/assistant.py`
  for CLI detection, usage and text replies. No MCP or desktop actions.
  `scripts/assistant-guide` bundles the project skills for each request.
  Use mock replies in tests unless the person approves a real prompt.
- `apps/terminal/app.json` selects `"sidebar": { "component": "terminal" }`.
  This is the only native component. Only the shipped `terminal` ID
  can select it. Keep the drawer bridge private to the shipped drawer.
  Never accept commands, shell arguments or terminal input from app code.
- Check `src/access.rs` and `src/install.rs` for manifest rules,
  `src/sidebar.rs` for discovery, isolation, VTE and the shell, and
  `src/bin/app.rs` and `src/surface.rs` for focus, lifetime and sizing.
  Keep the drawer sandbox intact. The native host starts the user's
  shell on demand via the session manager.
- Terminal keeps one session across tab switches and drawer toggles,
  including the normal 60-second idle timeout. After `exit`, New session
  starts a fresh shell. Avoid restarting the host over someone's session.

## Verify

Test an installed app with an unanswered, granted and revoked tab.
Check narrow and wide layouts, switching back from Notifications, F6,
and the icon-only strip. For native changes, check a shell variable
and PID across tab switches and a hide longer than 60 seconds. Check
`stty size` after dragging, Escape and Ctrl+C inside the shell, and
restart after exit. Use a disposable shell for these checks. See
`colibrium-app-release` for local testing and staging.
