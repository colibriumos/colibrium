<img src="assets/logo.png" width="96" height="96" alt="">

# Colibrium

A Linux desktop where apps are written in JavaScript, CSS and HTML, and
feel native.

The bar, the launcher, the settings and the lock are such apps
themselves. A small program in Rust shows each one, answers its calls
and decides what it may do. Underneath are WebKitGTK, Wayland, Hyprland
and Arch Linux. The name comes from the colibri, the hummingbird in the
logo.

**It is early.** It runs on one test computer. There is no installer
yet, and much is checked only there.

## Project goals

1. **Stunning UI and animation.** Give the desktop a distinctive visual
   identity. Make typography, spacing, and motion feel consistent across
   apps. Check how transitions look when interrupted or reversed.
2. **Exceptional performance.** Keep input responsive and animations
   smooth at 4K on a small computer. Measure frame times, memory use,
   and idle CPU and GPU activity. Stop redrawing when nothing changes.
3. **Effortless native app development with JavaScript and CSS.** Make it
   possible to build a useful app with HTML, CSS, and JavaScript, reuse web
   components, and see edits live. Common desktop features should be
   available through simple APIs without writing Rust.
4. **Security by default.** Isolate third-party builds and apps. Give each
   app only the access the user grants. Enforce permissions outside the
   app, make them revocable, and ask before an update expands access.

## What is there

- **Tiles** and a launcher that opens from the bar. Seven themes change
  the bar, controls, type and motion. Preview them in Theme.
- **The right drawer** shows recent and unread notifications and a native
  terminal. Notifications shows an unread count on its tab. The bar
  shows it even when the drawer is closed.
  Your shell keeps running when you change tabs or close the
  drawer. Drag the left edge to resize it or double-click to reset it.
  Press `+` to add an installed program, such as Slack, as a tab of its
  own. Right-click the tab to take it out again.
- **Assistant** in the drawer answers Colibrium questions through an
  installed Claude Code, Codex, GitHub Copilot, Pi or Hermes CLI. Your
  chosen provider receives recent messages and the bundled desktop guide
  and skills. The first three also show plan usage when available.
  Choose a model and reasoning effort in the composer where available.
  The CLI's billing applies. With Claude Code, Assistant can also change
  the theme, background, volume, text size, brightness, shortcuts and
  sleep times, and open apps. It shows each change and waits for your
  answer first. The other CLIs give advice only.
- **Websites** makes an app out of a website. Type an address, such as
  `gmail.com`, and the site gets a place in the launcher, a window and a
  sign-in of its own, and can be a tab in the drawer. A link to another
  site opens in your browser, and a file is saved in Downloads. The
  site's pages get nothing of the desktop to ask with.
- **Commands** makes an app out of a terminal command. Type one, such
  as `btop`, and it gets a place in the launcher and a window with a
  terminal that runs it, and can be a tab in the drawer. It runs as it
  does in your terminal, with nothing held back, so only you can make
  one: an app you install cannot be one.
- **Preview** shows a picture or a PDF. Open one in your file manager
  and it opens there. An app says in `app.json` which kinds of file it
  shows, and its page is handed the one file you opened and no other.
- **Editor** opens a file of text, coloured by its language, and saves
  what you change, or makes a new one. It asks before closing with
  changes, and before saving over a change something else made. The text is edited with
  Monaco, the editor of VS Code, in the desktop's own colours.
- **Calendar** opens from the date in the bar. Pick a date to see its
  week number and how far it is from today.
- **The desktop's own apps**: System, Software, Wi-Fi, Bluetooth, Sound,
  Display, Shortcuts, Theme, Background, Notifications, Power, and a
  list of what was copied lately.
- **Software** finds and installs Arch Linux's packages and the
  community's builds. A community build is made in a sandbox that sees
  none of your files, with a share of the memory and the processor.
- **Other programs** such as Chrome, VS Code and Steam start in a
  wrapper that keeps them from the desktop's own parts.
- **A login screen, a lock, sleep after a time alone**, and a start-up
  screen.
- **Super + C, V, X, A and Z** to copy, paste, cut, select all and undo.
  **Super + S** takes a picture of part of the screen.

## An app

An app is a folder with a manifest and a page, a background module or
both. This one may reach one site and nothing else:

```json
{
  "name": "Weather",
  "icon": "cloud-sun",
  "about": "The weather where you are",
  "access": [],
  "network": { "connect": ["https://api.open-meteo.com"] }
}
```

The page is plain HTML. What the desktop offers comes from one module.
An app that asks for `clipboard` can follow what was copied:

```js
import { watch } from "/desktop.js";

// Called now, and again whenever the value changes.
watch("clips", copied => console.log(copied.length, "things copied"));
```

An app can add `"sidebar": { "opens": "side.html" }`
to `app.json`. After approval, the drawer shows its name and icon. The
local page opens in a separate web view inside the drawer and closes
when you switch tabs. The desktop reserves native components for itself.

Add `"backend": "backend.js"` to run an ES module while signed in, even
with no windows open. After approval it starts on installation and on
each login. A backend can ship without `index.html`. Every view and the
backend use the same `/desktop.js` API, site list and access grants.
Use `events.on` and `events.emit` for live messages within the app and
request `storage` for JSON data that survives a restart.

Standalone apps run in their own services with private networks. A
call that needs access shows a card that lists everything the app asks
for, and the person answers. An answer can be taken back in System.
A backend cannot show a permission card. Use `clbr access <name>` to
review outstanding requests for an installed app.

The apps in [apps](apps) are the examples. Saved edits reload at once.
[Weather](https://github.com/colibriumos/weather) is a small one in a
repository of its own.

An app in a repository of its own on GitHub is installed from a
release, with one command:

```sh
clbr install github.com/colibriumos/weather
```

It takes the newest release, or the one named after an `@`. The app is
the release's file `app.tar.gz` if its maker packed one, and the
repository's files at the release's tag if not, with `app.json` at the
top. The installer only unpacks files. `clbr` says what the app asks
for, the person answers in the terminal, and the app goes into their own
folder, `~/.local/share/colibrium/apps`, with no password. `clbr list`
shows what was installed, `clbr update` brings each to its newest
release and asks first if that one asks for more, and `clbr remove`
removes the app, its saved data and its access grants.

## Try it

On Arch Linux it is a package. Tell the computer to trust the key that
signs it, once:

```sh
curl -fsSLO https://raw.githubusercontent.com/colibriumos/colibrium/main/packaging/colibrium.asc
sudo pacman-key --add colibrium.asc
sudo pacman-key --lsign-key CC3EC3E7DCFA05AB949B044CE7535C9ECF264310
```

Add the package repository at the end of `/etc/pacman.conf`:

```ini
[colibrium]
Server = https://github.com/colibriumos/colibrium/releases/download/repo
```

Then install it:

```sh
sudo pacman -Sy colibrium
```

`make package` makes the same package from this tree, to install with
`sudo pacman -U packaging/colibrium-*.pkg.tar.zst`.

Installing it installs what the desktop needs:
[packaging/PKGBUILD](packaging/PKGBUILD) names every package. It adds
an entry, Colibrium, for login screens that list sessions. The programs
go to `/usr/lib/colibrium` and the apps, themes and pictures to
`/usr/share/colibrium`.

While working on it, the same files are copied to a test computer over
SSH, which asks once for the `sudo` password there:

```sh
make web-deploy HOST=user@host
```

`make local` runs the same desktop in a window on a computer that
already runs Hyprland, with **Alt** as its key. It needs `webkitgtk-6.0`,
`vte4`, `python` and `swaybg`.

`make web-check` runs the tests and the other checks.

| Keys | |
| --- | --- |
| Super + Space | The launcher |
| Super + Shift + V | What was copied lately |
| Super + S | A picture of part of the screen |
| Super + O | Pops the tile in use out to the middle, or puts it back |
| Super + L | The lock |
| Super + , | System |

## License

[MIT](LICENSE). The fonts and the icons are their makers', each with its
license beside it in [assets](assets) and [design/fonts](design/fonts).
