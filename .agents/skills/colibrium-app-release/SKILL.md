---
name: colibrium-app-release
description: Test a Colibrium app locally, stage bundled pages, diagnose clbr install or update, or prepare a GitHub release and app.tar.gz. Use for distribution and verification of Colibrium apps.
---

# Testing, trying and releasing a Colibrium app

## Test what can be tested off the desktop

Keep logic out of the page: a module with no DOM and no `/desktop.js`
(times, parsing, sorting, what the bar says) is tested with Node, which
needs nothing installed:

```js
// timer.test.js
import test from "node:test";
import assert from "node:assert/strict";
import { left } from "./timer.js";

test("a paused timer keeps its time", () => {
  const paused = { ends: null, kept: 600_000 };
  assert.equal(left(paused, Date.now() + 5_000), 600_000);
});
```

```sh
node --test            # every *.test.js
node --check app.js    # each page script parses
```

Use the project's Node version and module settings. A standalone app
can add `{ "type": "module" }` to `package.json` for ES modules. Run
`node --check` on every page script. To execute a page in a test,
provide a DOM and mocks for any desktop APIs it imports.

## Try an app before publishing

`clbr install` accepts a GitHub source. For local testing on a
Colibrium session, use a temporary app folder without publishing.

1. Choose a fresh lowercase ID using letters, digits and hyphens.
   Check for conflicts in both the bundled and user app folders.
   Keep an existing install and its permissions intact.
2. Copy the plain files to
   `${XDG_DATA_HOME:-$HOME/.local/share}/colibrium/apps/<id>/`.
   Include `app.json` and `index.html` or a declared backend. Use real files, including each
   popup, refresh and sidebar entry page. The launcher discovers the
   folder independently of `clbr list`, which lists recorded installs.
3. Open it via the launcher or run `/usr/lib/colibrium/start-app <id>`
   from the session. With `CLBR_CONSOLE=1` before that command, what
   the page writes to its console, and an error nothing caught, goes
   to the service's log: `journalctl --user -u 'clbr-app-<id>-*' -f`.
   A worker's console is not carried. Use the normal sandbox and access cards. Local
   copying skips installer validation. Never grant access by editing
   the answer store. Reopen a sidebar page by switching away and back.
4. Test narrow and wide, with access granted, denied and revoked while
   open. Test each requested entry point. Reset test permissions using
   System and remove only the temporary app you created. Follow
   the repository instructions for recording test machine changes.

## Releases

Treat publishing, pushing and installing as separate actions. Only
perform those covered by the request. A test or packaging request can
finish with a checked local artifact.

- A public GitHub repo with a latest release supports
  `clbr install github.com/<owner>/<repo>` and `clbr update`.
  An explicit `@<tag>` skips latest-release lookup and can use the
  tagged source archive even without a release asset.
- Include `app.json` and `index.html` or the declared backend at the archive root or under
  one common directory. A source repo should also explain the app,
  access requests, installation and removal, and include a license.
- Use `clbr list` to find the exact installed ID. `clbr update <id>`
  targets one app. Omitting the ID updates all recorded apps.
  `clbr remove <id>` removes a recorded install.

### An app that is built first

Pack the contents of the build directory so the manifest and entry
page sit at the archive root.

```sh
npm run build                                  # into dist/, with app.json and index.html
tar -czf app.tar.gz -C dist .
tar -tzf app.tar.gz                            # verify the final archive
```

Verify each manifest entry page and every relative import in the packed
files. When publishing is requested, attach `app.tar.gz` to the intended
release. Without that asset, the installer tries the tagged source.

The build output must still obey the page rules in colibrium-app: no
inline scripts or styles, no CDN, relative paths for the app's own
files, absolute `/desktop.js` for the desktop's. Set the bundler's base
to `./` and keep `/desktop.js`, `/kit.js` and `/lit.js` as externals.

### What install refuses

| Refused | Fix |
| --- | --- |
| Latest release lookup fails | Check the source and published releases, or specify an existing tag explicitly |
| No `app.json`, unreadable, or no entry point | Supply `index.html` or a packaged `backend` module alongside the manifest |
| Name missing, over 40 characters, or a desktop app's name | Rename |
| `surface` other than `tile` / `panel`, or `"under": "bar"` | Use a tile or panel and optional `bar` or `sidebar` entries |
| Invalid sidebar page or component | Use exactly `"sidebar": { "opens": "side.html" }`, include the local page, and supply a main page or backend. Native components are reserved for the desktop. |
| Invalid backend | Name a local `.js` or `.mjs` file with a relative path. No shell commands or URLs. |
| Links, devices, paths outside the folder, a file twice | Only plain files and folders |
| Over 32 MiB downloaded, 64 MiB or 4000 files unpacked | Ship less |

Unknown access kinds are not refused: the person is told the app asks
for something the desktop does not give.

## Updates

`clbr update` takes each installed app to its newest release.

- With unchanged access, existing answers stay in place.
- More access (a new kind, or new sites): it stops and asks first.
- Access no longer asked for is removed.
- Reopen the app to check the new release. Switch away from a sidebar tab
  and back to create a new view.

## An app that ships with the desktop

Bundled apps live in `apps/<id>/`. Add syntax
checks and relevant JS tests under `web-check` in `Makefile`. Run
`make web-check`. A WebKit build now needs GTK 4 VTE (`vte4` on Arch).
`make local` runs a nested desktop on a Hyprland machine.

Choose the smallest deployment that covers the change when authorised.

- `tools/stage --pages <empty-folder>` stages the bundled apps, themes
  and wallpaper page locally. `scripts/web sync <host>` installs this
  set remotely and can remove obsolete bundled entries.
- Changes to `src/desktop.css`, `src/desktop.js`, `src/kit.js`, Rust
  or native components require rebuilt binaries. `make web-deploy HOST=<host>`
  deploys the full test desktop. Inspect `scripts/web` and `tools/stage`
  for its scope. Page sync alone leaves embedded resources unchanged.
- Reopen affected views and verify the installed build. Check for a
  running native Terminal before any drawer restart. Record actual
  changes and missing verification. Keep release and test steps separate.