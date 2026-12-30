---
name: colibrium-app-access
description: Choose Colibrium app permissions, call /desktop.js, handle watches and revocation, or diagnose access cards, NotAllowedError and network failures.
---

# Calling the desktop, and access

Use the smallest set of permissions that covers the feature. Check
`src/desktop.js` for wrappers and payloads, `PARTS` in `src/app.rs`
for the host checks, and `src/access.rs` for manifest rules. In an app,
`await describe()` from `/desktop.js` returns entries with `name`,
`kind`, `access` and `about`. A `value` can be watched.

## When the desktop asks

- `clbr install` lists requested access. Accepting grants the listed
  permissions together. An update asks again for added access.
- Starting a page can present a native card for unanswered permissions
  before the first API call. A later request in the `ask` state can also
  pause for a card. Trigger sensitive actions deliberately.
- System → Access can deny a permission or reset it to `ask` while a page
  is open. Apps cannot grant themselves access. Treat stored data from
  a revoked source as stale and clear it from the UI.

## Two ways to talk

| Form | Use |
| --- | --- |
| `await notify("Done", "25 minutes are over")` | A call. Resolves with the answer, rejects with a reason. |
| `const stop = watch("sound", renderSound, showProblem)` | A value the desktop keeps. `renderSound` receives the current value and subsequent changes. `showProblem` receives an error if the desktop ends the watch. Call `stop()` to end it. |

Never poll a value that can be watched.

## Access kinds

Declare required permissions in `app.json` under `access`, except for
the four derived permissions below. Read and change grants are separate.

| Kind | Calls and watches |
| --- | --- |
| `storage` | App-private JSON. `storage.get(key)` returns null if absent. `storage.set(key, value)` replaces up to 60 KiB per key, at most 256 keys. `storage.remove(key)` deletes one. Removed on uninstall. |
| `notifications.send` | `notify(title, body)` |
| `notifications` | Watch `notifications` for live banners. `notifications.expire(id)` keeps history. `notifications.dismiss(id)` removes the notice. |
| `notifications.history` | Watch `notifications.history` and call `notifications.update(ids, action)` with `"read"`, `"unread"` or `"clear"`. |
| `apps.list` / `apps.open` | `apps.list()` returns entries. `apps.open(entry.app)` opens by ID. `apps.icon(entry.app)` constructs a URL. |
| `programs.running` / `programs.quit` | watch `programs.running`; `programs.quit(start)` |
| `system.stats` | `system.stats()`, watch `system.stats` |
| `workspaces` | watch `workspaces`; `workspaces.show(id)` |
| `sound` / `sound.change` | watch `sound`; `sound.set({ volume, muted })` |
| `displays` / `displays.change` | watch `displays`; `displays.set(...)`, `displays.keep()` |
| `wifi` / `wifi.change` | `wifi` covers the watch and `wifi.scan()`. Changes cover `join`, `leave`, `forget` and `set`. |
| `bluetooth` / `bluetooth.change` | `bluetooth` covers the watch and `bluetooth.search()`. Changes cover `connect`, `answer`, `disconnect`, `forget` and `set`. |
| `background` / `background.change` | `background.list()`, `colours(id)`; `background.set(id)` |
| `look` / `look.change` | `look.list()`; `look.set({ theme, accent })` |
| `clipboard` | watch `clips`; `clips.paste(id)`, `clips.forget(id)` |
| `keys` / `keys.change` | `keys` covers the watch and `keys.name()`. Changes cover `next`, `add`, `set`, `reset` and `remove`. |
| `awake` | watch `awake`; `awake.set(...)` |
| `power` | `power.do(action)` takes `"lock"`, `"sleep"`, `"leave"`, `"restart"` or `"off"`. Confirm actions that close programs. |
| `launcher` | `launcher.show()` |
| `packages` | `packages.search`, `lookup`, `installed`, `info` and package icons |
| `packages.community` | `packages.community(query)` sends the query to the community package service. |
| `packages.change` | `packages.install`, `remove` and watch `packages.progress`. `packages.build` also needs `packages.community`. |

## Derived permissions

| Manifest entry | Permission | Effect |
| --- | --- | --- |
| `bar` | `bar.item` | Placement, `bar.set(text)` and watch `bar.pressed` for a menu |
| `sidebar.opens` | `sidebar.item` | Placement of the installed page. Revocation removes the tab and releases its view. |
| `network.connect` | `network` | Access to the listed HTTPS origins. Shared by all surfaces and the backend. |
| `backend` | `background.run` | Persistent ES module and same-app `events.emit(name, data)` / `events.on(name, receive, stopped)`. The latter returns an unsubscribe function. |

Keep event messages within 16 KiB of JSON including the envelope. Event
names and storage keys use 1–96 ASCII letters, digits, dots, underscores
or hyphens, with no leading dot. A backend receives NotAllowedError on
unanswered desktop calls, and the person gets one notification. Use
`clbr access <name>` to approve them in the terminal. A backend may use
only `network`, `storage`, `events`, `bar.set`, `notifications.send` and
`system.stats`. Every other kind throws NotAllowedError there, even when
the app was allowed it: call it from a view. See `colibrium-app`.
Changes to its grants can restart the backend. Storage
holds plain JSON and is unsuitable for credentials.

Keep these names out of `access`. Use `bar.items` only for a bar that
displays and opens other apps' items. `access.manage` is restricted to
System. `closeWindow()`, `access.state(kind)` and `describe()` need no
grant. The embedded sidebar has no window-close handler.

## Every refusal is shown

The person must never wonder why something did not happen. When a call
rejects, show what could not be done and what to do about it, in the
page, near the thing that failed.

```js
import { notify } from "/desktop.js";

const trouble = document.querySelector('[role="alert"]');
try {
  await notify("Time is up", "25 minutes of focus are over.");
} catch (error) {
  // error.name is "NotAllowedError" when the person said no or turned it off.
  // error.message is the desktop's own sentence: it says who refused and where to change it.
  trouble.textContent = error.message;
  trouble.hidden = false;
}
```

| Error name | Means |
| --- | --- |
| `NotAllowedError` | Not allowed: the person said no, turned it off in System, or `app.json` does not list it. The message says which. |
| `TypeError` | The input was wrong. The message says what. |
| `InvalidStateError`, `NotFoundError`, `AbortError`, `OperationError`, `PasswordError` | Call-specific; `src/desktop.js` says when each is used. |

## Before asking, look

`await access.state(kind)` returns `"allowed"`, `"denied"` or `"ask"`
without opening a card. Undeclared and unknown kinds also return
`"denied"`. Check the manifest before telling someone to change settings.

A stopped watch calls its third argument with an error. Offer a retry
after the user changes access. Avoid duplicate subscriptions and call
the returned stop function when removing a view in a live page. See
`colibrium-sidebar` for an example that clears the last reading on error.

## Reaching a website

```json
{ "network": { "connect": ["https://api.open-meteo.com", "https://tiles.example.org:8443"] } }
```

- Use an HTTPS origin with a dotted host name and optional port. Omit
  paths, trailing slashes, wildcards and IP addresses.
- The page uses `fetch`. A helper outside the app's private network makes
  the connection. Browser CORS checks still apply.
- A request to a site not listed is stopped before it is made. The person
  is told, and `fetch` rejects with a `TypeError`. Show "could not be
  reached" in the page too.
- Images from a site cannot be put in `<img src>`: `img-src` allows only
  the app's files and `data:`. Fetch them and use a `data:` address.
- Never send a person's name, email or other details to a site unless
  the app exists to do that, and say so in its `about`.

## Verify access

Try grant, denial, reset to ask and revocation during use. Check the
page still works without optional access. For a tab, revoke placement
separately from the permission its content uses. See `colibrium-sidebar`.
For a bar item, distinguish a disabled item from a failed text update.
For network failures, distinguish a missing grant or unlisted origin
from a failed response. Do not assume every fetch error means denial.