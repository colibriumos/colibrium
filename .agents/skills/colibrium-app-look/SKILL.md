---
name: colibrium-app-look
description: Style Colibrium apps with desktop.css and kit.js. Use for theme tokens, responsive tiles, list and detail views, search, popup or sidebar layout, icons, keyboard navigation and motion.
---

# How a Colibrium app looks

Use `/desktop.css` and `/kit.js` for the shared appearance and behaviour.
Check `src/desktop.css` and `src/kit.js` on the target branch when
available. See `apps/gallery` for controls and `apps/software` for a
searchable list with details.

## The frame

For a standalone window, place navigation, header and scrolling content
directly inside `<body>`.

```html
<body>
  <nav>...one button per place in the app...</nav>   <!-- only with 2+ places -->
  <header><h1>Focus</h1> ...controls on the right... </header>
  <main>...the only part that scrolls...</main>
</body>
```

Alternatively, use the kit frame. Its side navigation becomes a row in
a narrow tile.

```html
<clbr-app name="Shortcuts">
  <div slot="tools">
    <clbr-search><input type="search" aria-label="Search shortcuts"></clbr-search>
    <button class="primary">Add</button>
  </div>
  <clbr-page name="All">...</clbr-page>
  <clbr-page name="Yours">...</clbr-page>
</clbr-app>
```

`slot="bar"` puts controls at the right of the header. `slot="tools"` is
a row above the content, as wide as the content, that stays while it
scrolls: a search field and what goes with it. Controls line up with the
content's edges, never floating at the window's far right.

## Search, tabs and details

- `<clbr-toolbar>` and `<clbr-search>` are CSS wrappers. Provide an
  actual search input with an accessible name. Put it in a toolbar
  for a single view or in `slot="tools"` in `<clbr-app>`.
- Inside `<clbr-tabs aria-label="Views">`, use direct child buttons
  with `aria-pressed`. The kit handles arrow keys, Home and End via
  button clicks. The app updates pressed states and visible content.
- With `<clbr-split>`, keep the list in the default slot. Leave it full
  width until selection. Add a single child with `slot="detail"` when
  selected. On `dismiss`, remove the child and clear selection. A
  `data-close` control and Escape can emit that event. Mark the active
  row with `selected` or the active button with `aria-pressed`.
- A bar popup gets `<main class="clbr-popup">` and the host's animation.
  A sidebar page gets the space below the existing tabs. Keep its
  background transparent and allow vertical scrolling. Test near 200
  logical pixels wide as well as the default fifth of the monitor.
  See `colibrium-bar-item` and `colibrium-sidebar` for worked examples.

## Controls

| Need | Write |
| --- | --- |
| The main action | `<button class="primary">` (one per view) |
| An action that destroys | `<button class="danger">`, and confirm with `ask()` |
| A quiet action in a row | `<button class="plain">` |
| On / off | `<input type="checkbox" role="switch">` |
| One of a few | `<clbr-choice value="a"><option value="a">A</option>...</clbr-choice>` |
| Grouped settings or items | `<clbr-list label="..."><clbr-row label="..." detail="..." state="..." tone="good">control</clbr-row></clbr-list>` |
| Pick one row | `<clbr-list select>` emits `change`. `<clbr-list act>` emits `act`. Read `event.detail.value` from rows with `value`. |
| List with a detail pane | `<clbr-split>` |
| Nothing to show yet | `<clbr-empty label="No timers yet" detail="..."><button class="primary">Start one</button></clbr-empty>` |
| An icon | `<clbr-icon name="timer"></clbr-icon>` (use a name from `assets/icons/lucide.tsv`) |
| Another app's picture | `<clbr-mark>` with `mark.of = app` from `apps.list()` |
| A question that must be answered | `await ask({ title, text, act, danger, field })` from `/kit.js` |
| "Saved", "Copied" | `note("Saved")` from `/kit.js` |
| What went wrong | A `<p role="alert">` of your own, coloured `var(--danger)`. `.clbr-popup .trouble` adds spacing |
| Slider, progress, fields | plain `<input type="range">`, `<progress>`, `<input>`, `<select>` |

For elements exposing shadow parts, target the documented part, e.g.
`clbr-row::part(label)`. Check the element's template in `src/kit.js`.

## Values, never literals

Every colour, size of type, corner, space and duration comes from a
variable. A theme changes them, and the app changes with it.

| For | Variables |
| --- | --- |
| Text | `--ink`, `--quiet`, `--heading-ink` |
| Ground and layers | `--ground`, `--raised`, `--fill`, `--fill-bright`, `--line`, `--selected` |
| Surfaces | `--surface-raised`, `--surface-overlay`, `--panel-fill`, `--panel-selected`, `--panel-wash` |
| Glass | `--glass` (a sheet of it), `--glass-edge`, `--glass-shade` |
| Colour | `--accent`, `--on-accent`, `--glint`, `--good`, `--warn`, `--danger`, `--focus-ring` |
| Type families | `font-family: var(--text)` (already set), `var(--figures)` for numbers and code |
| Type weights | `--weight` (reading), `--strong` (names, headings; the heaviest) |
| Type sizes | `--text-caption`, `--text-body`, `--text-title`, `--text-display` (1.6rem, the largest). A bigger figure is a `clamp()` of your own in `rem` or `cqw` |
| Corners | `--round`, `--round-large`, `--round-panel` |
| Space | `--space-1` ... `--space-8` |
| Motion | Durations `--quick`, `--calm`, `--duration-fast` and `--duration-normal`. Easing `--settle`, `--ease-enter` and `--ease-exit`. |

Prefer semantic tokens. Derive a tint with
`color-mix(in oklab, var(--accent) 14%, transparent)` when no token fits.
Keep the default tile background so glass and opaque themes both work.
Use the theme's selected fill for active rows and keep the keyboard
focus ring visible. Avoid adding a stripe at the left edge.

## Size and density

- A tile is resized by the person from about 320 px wide to a whole 4K
  screen. Use `container-type: inline-size` and `cqw`, `clamp()`, and
  `@container` queries, not fixed widths.
- Rows are not tall: let `<clbr-row>` set the height.
- Text sizes come from the type variables; big figures use `--figures`
  with `font-variant-numeric: tabular-nums`.

## Words

- Sentence case. No ALL CAPS labels, no "Submit", no "Error:".
- A button says what happens: "Start", "Pause", "Remove timer".
- An error says what could not be done and what to do: "Notifications
  are off for Focus. Turn them on in System, under Access."
- Never write another app's name or what it does by hand; read it from
  `apps.list()`.

## Motion

Use the motion variables for opening, choosing and confirming. Prefer
opacity and transforms for short transitions. Respect reduced motion
in custom CSS and stop timers for work that is out of view.

## Check it on the screen

When a target is available, check narrow and wide layouts against
Software or System. Compare glass and opaque themes, such as Sheer and
Flat. Check keyboard access, long labels, search with no selection,
opening and dismissing details, and quickly reversing transitions.
Restore the original theme and layout after testing. Report anything
you could only check in source.