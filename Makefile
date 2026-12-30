# The test computer, as SSH names it: make web-deploy HOST=user@host
HOST ?= $(error Say which computer: add HOST=user@host)

.PHONY: deploy
deploy:
	cargo build --release --locked
	./deploy.sh "$(HOST)"

# Optional local linker cache on builders without WebKitGTK installed.
export PKG_CONFIG_PATH := $(CURDIR)/target/webkit/usr/lib/pkgconfig$(if $(PKG_CONFIG_PATH),:$(PKG_CONFIG_PATH))

.PHONY: web-deploy sync watch
web-deploy:
	./scripts/web deploy "$(HOST)"

sync watch:
	./scripts/web $@ "$(HOST)"

# Makes the desktop's login screen the first thing the host shows when it
# starts. It needs greetd installed there, and a deploy before it.
.PHONY: web-login web-boot
web-login:
	./scripts/web login "$(HOST)"

# Shows the desktop's mark while the host starts and stops. Plymouth must be installed there.
web-boot:
	./scripts/web boot "$(HOST)"

# The desktop in a window on this machine. WORKSPACE=11 puts it full screen there.
.PHONY: local console
local:
	./scripts/local

# From a text console: the desktop as a session of its own. CARD=/dev/dri/card2
# keeps it to that graphics card.
console:
	./scripts/local console

# The package for Arch Linux, made from this tree: packaging/colibrium-<version>-x86_64.pkg.tar.zst.
# On a computer it is installed with: sudo pacman -U <that file>
.PHONY: package flea-package
package:
	cd packaging && makepkg --force

# Flea, which the desktop's package needs. Nothing is built: its maker's
# release is laid out as a package.
flea-package:
	cd packaging/flea && makepkg --force --nodeps

.PHONY: web-check web-libs
web-check:
	node --check web/sky.js
	node --check src/kit.js
	node tests/relook.test.cjs
	node --check apps/system/app.js
	node --check apps/monitor/app.js
	node --check apps/gallery/app.js
	node --check apps/software/app.js
	node --check apps/background/app.js
	node --check apps/theme/app.js
	node --check apps/launcher/app.js
	node --check apps/launcher/find.js
	node apps/launcher/find.test.js
	node --check apps/launcher/ring.js
	node apps/launcher/ring.test.js
	node --check apps/bar/app.js
	node --check apps/calendar/app.js
	node --check apps/drawer/app.js
	node --check apps/assistant/sidebar.js
	node --check apps/assistant/tools.js
	node apps/assistant/tools.test.js
	sh -n scripts/assistant-guide
	python3 -B tests/assistant_test.py
	node apps/calendar/dates.test.js
	node --check apps/notifications/app.js
	node --check apps/sound/app.js
	node --check apps/sound/popup.js
	node --check apps/sound/sound.js
	node --check apps/display/app.js
	node apps/display/layout.test.js
	node --check apps/bluetooth/app.js
	node apps/bluetooth/bluetooth.test.js
	node --check apps/running/app.js
	node --check apps/running/menu.js
	node apps/running/running.test.js
	node --check apps/power/menu.js
	node --check apps/power/app.js
	node apps/power/power.test.js
	node --check apps/clipboard/app.js
	node apps/clipboard/list.test.js
	node --check apps/shortcuts/app.js
	node apps/shortcuts/shortcuts.test.js
	node --check apps/wifi/app.js
	node --check apps/wifi/refresh.js
	node apps/wifi/wifi.test.js
	node --check apps/websites/app.js
	node --check apps/preview/app.js
	node --check apps/preview/zoom.js
	node apps/preview/zoom.test.js
	node --check apps/editor/app.js
	node --check apps/editor/names.js
	node --check apps/editor/look.js
	node --check apps/editor/json.js
	node apps/editor/editor.test.js
	node --check src/desktop.js
	node tests/backend.test.mjs
	node --check lockscreen/lock.js
	node --check benchmark/panel.js
	node --check benchmark/timing.js
	node --check benchmark/pointer.js
	bash -n benchmark/run
	bash -n benchmark/omarchy-start
	bash -n scripts/web
	bash -n scripts/local
	sh -n tools/publish
	sh -n scripts/start-app
	sh -n scripts/open-file
	sh -n scripts/start-host
	sh -n scripts/start-agent
	sh -n scripts/start-lock
	sh -n scripts/start-shot
	sh -n scripts/start-clips
	sh -n scripts/start-idle
	sh -n scripts/greet
	sh -n scripts/start-wallpaper
	sh -n scripts/session
	sh -n scripts/places
	sh -n scripts/move-choices
	sh -n tools/stage
	sh -n tools/repo
	bash -n packaging/PKGBUILD
	bash -n packaging/flea/PKGBUILD
	grep -qx "version = \"$$(sed -n 's/^pkgver=//p' packaging/PKGBUILD)\"" Cargo.toml
	cargo fmt --check
	cargo test --locked --release --all-features
	cargo clippy --locked --release --all-features --all-targets -- -D warnings

# Optional on a trusted Arch target with the same architecture and ABI.
web-libs:
	mkdir -p target/webkit
	ssh "$(HOST)" 'cd / && tar czf - usr/lib/lib{javascriptcoregtk,webkitgtk}-6.0.so* usr/lib/pkgconfig/{javascriptcoregtk,webkitgtk}-6.0.pc usr/lib/libvte-2.91-gtk4.so* usr/lib/pkgconfig/vte-2.91-gtk4.pc' | tar xzf - -C target/webkit
	sed -i 's|^libdir=.*|libdir=$(CURDIR)/target/webkit/usr/lib|' target/webkit/usr/lib/pkgconfig/*.pc

.PHONY: benchmark
benchmark:
	@cargo build --locked --release --features web --example scale
	@./scripts/web benchmark "$(HOST)" $(CASES)
