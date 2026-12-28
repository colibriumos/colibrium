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

- **Tiles**, with a bar in three pieces and a launcher that opens out of
  it. Themes change glass, colours, corners, type and the bar.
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

An app is a folder with a page and a file that says what it is and what
it asks for. This one may reach one site and nothing else:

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

Each app runs in a service of its own with no network of its own. A
call that needs access shows a card that lists everything the app asks
for, and the person answers. An answer can be taken back in System.
Nothing is refused in silence: the desktop says what it stopped and why.

The apps in [apps](apps) are the examples, [weather](apps/weather) the
smallest. Saved edits reload at once.

## Try it

It is built on one computer and copied to another over SSH:

```sh
make web-deploy HOST=user@host
```

The other computer needs Arch Linux and these packages: `hyprland`,
`webkitgtk-6.0`, `gtk4-layer-shell`, `greetd`, `plymouth`, `hypridle`,
`grim`, `mesa`, `xorg-xrdb`, `swaybg`, `qt5-wayland`, `ttf-dejavu`,
`archlinux-appstream-data`, `papirus-icon-theme`, `ghostty`, `pipewire`,
`pipewire-pulse`, `pipewire-alsa`, `wireplumber`, `ddcutil`, `libpulse`,
`bluez` and `networkmanager`. The files go to `/opt/colibrium` and
belong to root, so the deploy asks once for the `sudo` password there.

`make local` runs the same desktop in a window on a computer that
already runs Hyprland, with **Alt** as its key. It needs `webkitgtk-6.0`
and `swaybg`.

`make web-check` runs the tests and the other checks.

| Keys | |
| --- | --- |
| Super + Space | The launcher |
| Super + Shift + V | What was copied lately |
| Super + S | A picture of part of the screen |
| Super + L | The lock |
| Super + , | System |

## License

[MIT](LICENSE). The fonts and the icons are their makers', each with its
license beside it in [assets](assets) and [design/fonts](design/fonts).
