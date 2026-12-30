-- A computer runs this as its whole session, from /usr/lib/colibrium,
-- which belongs to root. "make local" runs it in a window on a development
-- machine, with its own files, modifier key and terminal.
local home = os.getenv("CLBR_HOME") or "/usr/lib/colibrium"
local mod = os.getenv("CLBR_MOD") or "SUPER"
local terminal = os.getenv("CLBR_TERMINAL") or "ghostty --font-size=18"

hl.monitor({ output = "", mode = "3840x2160@60", position = "auto", scale = 1 })
-- Where the desktop keeps what is the person's: what they chose, and what
-- this computer remembers. The programs name the same folders in
-- src/place.rs. Only a whole path from the session counts.
local function ours(said, usual)
    local folder = os.getenv(said)
    if not folder or folder:sub(1, 1) ~= "/" then
        folder = os.getenv("HOME") .. usual
    end
    return folder .. "/colibrium"
end
local choices = ours("XDG_CONFIG_HOME", "/.config")
local state = ours("XDG_STATE_HOME", "/.local/state")
-- What the person chose in Display, one monitor to a line: its description,
-- mode, place, scale and turn. The lines are read as text, never run.
local chosen = io.open(state .. "/displays")
if chosen then
    for line in chosen:lines() do
        local monitor, mode, position, scale, turned =
            line:match("^([^\t]+)\t(%d+x%d+@[%d.]+)\t(%-?%d+x%-?%d+)\t([%d.]+)\t(%d)$")
        if monitor then
            hl.monitor({
                output = "desc:" .. monitor,
                mode = mode,
                position = position,
                scale = tonumber(scale),
                transform = tonumber(turned),
            })
        end
    end
    chosen:close()
end
hl.config({
    -- Tiles: every window gets a share of the screen. Colours follow the logo.
    general = {
        layout = "dwindle",
        gaps_in = 5,
        gaps_out = 10,
        border_size = 1,
        resize_on_border = true, -- drag the edge between two tiles
        -- One hairline round each tile: the flame for the tile in use, and the edge of a popup's card for the others.
        col = { active_border = "rgba(f4553abf)", inactive_border = "rgba(ffffff1a)" },
    },
    dwindle = { preserve_split = true }, -- a split keeps its direction, so Super + J can flip it
    -- A see-through window gets what is behind it, blurred by the compositor.
    -- Corners and shadow are those of a popup's card: the kit's --round-panel and --glass-shade.
    decoration = {
        rounding = 12,
        blur = { enabled = true, size = 10, passes = 3 },
        shadow = { enabled = true, range = 54, render_power = 2, color = "rgba(00000061)", offset = { 0, 22 } },
    },
    -- If the lock stops while the screen is locked, a new one may take its
    -- place. Without this the screen would stay shut with nothing to open it.
    misc = { disable_hyprland_logo = true, disable_splash_rendering = true, allow_session_lock_restore = true },
    -- A program that speaks only X is shown at the screen's own pixels and
    -- not stretched, so it is sharp at any scale. The desktop tells it how
    -- large to draw when it starts it.
    xwayland = { force_zero_scaling = true },
    ecosystem = { no_update_news = true, no_donation_nag = true },
})
-- Moving tiles and the drawer travel the same distance on the same
-- curve. Keep the outgoing sheet visible until it reaches the edge.
hl.curve("reflow", { type = "bezier", points = { {0.31, 0.1}, {0.55, 1} } })
hl.curve("fadeAtEnd", { type = "bezier", points = { {0.75, 0}, {1, 0.05} } })
local slide = 3.6
local function reflow(enabled)
    hl.animation({ leaf = "windowsMove", enabled = enabled, speed = slide, bezier = "reflow" })
    hl.animation({ leaf = "layersIn", enabled = enabled, speed = slide, bezier = "reflow", style = "fade" })
end
reflow(true)
-- A new eased move on every drag event leaves the edge behind the
-- pointer. Follow the hand directly. These two animation settings are
-- shared, so restore them here even if the drawer closes mid-drag.
local resume
function clbr_drawer_drag()
    if resume then
        resume:set_timeout(100)
        return
    end
    reflow(false)
    resume = hl.timer(function()
        resume = nil
        reflow(true)
    end, { timeout = 100, type = "oneshot" })
end
hl.animation({ leaf = "layersOut", enabled = true, speed = slide, bezier = "reflow", style = "fade" })
hl.animation({ leaf = "fadeLayersIn", enabled = true, speed = 1.2, bezier = "default" })
hl.animation({ leaf = "fadeLayersOut", enabled = true, speed = slide, bezier = "fadeAtEnd" })
hl.on("hyprland.start", function()
    hl.exec_cmd(home .. "/start-wallpaper")
    hl.exec_cmd(home .. "/start-host")
    hl.exec_cmd(home .. "/start-agent")
    -- Locks, darkens and sleeps after a time with nobody there.
    hl.exec_cmd(home .. "/start-idle")
    -- Remembers what is copied, until the person logs out.
    hl.exec_cmd(home .. "/start-clips")
    hl.exec_cmd(home .. "/start-app bar")
    hl.exec_cmd(home .. "/start-app notifications")
    hl.exec_cmd(home .. "/start-app sound")
end)
-- A panel floats over the tiles, the bar runs along the top, notifications
-- stack in the corner and the sound level shows low in the middle. Where their pages paint nothing, or only a shadow,
-- nothing is blurred.
-- Behind a panel that hangs under the bar the desktop dims the whole screen with a window of its own, "clbr-dim".
-- That one is not blurred: with it blurred, the panel drew half its frames for a quarter of a second each time
-- it opened.
hl.layer_rule({ match = { namespace = "^clbr-(panel|bar|corner|sign)$" }, blur = true, ignore_alpha = 0.35 })
-- Only wallpaper sits behind the reserved strip. Reuse its blur while
-- the tiles resize instead of sampling the moving windows.
hl.layer_rule({ match = { namespace = "^clbr-drawer$" }, animation = "slide right", blur = true, xray = true, ignore_alpha = 0.35 })
-- The window a program picks a file in comes from the system: the file
-- manager draws it, or GTK does. It is not a tile. It floats in the middle,
-- over the program that asked, and is gone once the person chose.
hl.window_rule({
    match = { class = "^(com\\.thisisgm\\.flea\\.picker|xdg-desktop-portal-gtk)$" },
    float = true,
    center = true,
    size = { 1100, 700 },
})
-- Every shortcut says which group it belongs to and what it does, as
-- "Group: what it does". Shortcuts lists them from the compositor itself.
-- They are bound further down, once the keys the person gave some of them
-- are known.
local desk = {}
-- Keys written one way, whatever way a line here wrote them: the held ones
-- in a set order, then the key.
local function written(keys)
    local held, last = {}, nil
    for part in keys:gmatch("[^+%s]+") do
        if last then
            held[last:upper()] = true
        end
        last = part
    end
    local parts = {}
    for _, name in ipairs({ "SUPER", "CTRL", "ALT", "SHIFT" }) do
        if held[name] then
            parts[#parts + 1] = name
        end
    end
    local coded = last:match("^code:") or last:match("^mouse:")
    parts[#parts + 1] = coded and last or last:upper()
    return table.concat(parts, " + ")
end
local function key(keys, does, dispatcher, options)
    options = options or {}
    options.description = does
    desk[#desk + 1] = { from = written(keys), now = keys, dispatcher = dispatcher, options = options }
end
local function open(app)
    return hl.dsp.exec_cmd(home .. "/start-app " .. app)
end
key(mod .. " + SPACE", "Desktop: Shows the launcher", open("launcher"))
key(mod .. " + B", "Desktop: Hides the bar, or shows it again", open("bar"))
key(mod .. " + RETURN", "Desktop: Opens a terminal", hl.dsp.exec_cmd(terminal))
key(mod .. " + L", "Desktop: Locks the screen", hl.dsp.exec_cmd(home .. "/start-lock"))
-- The apps that come with keys. Nothing here says what an app is called:
-- "@name" is the app, and Shortcuts shows its own name and picture.
for _, with in ipairs({ { "COMMA", "system" }, { "M", "monitor" }, { "G", "gallery" }, { "K", "shortcuts" }, { "SHIFT + V", "clipboard" } }) do
    key(mod .. " + " .. with[1], "Apps: @" .. with[2], open(with[2]))
end
-- The screen dims, and the part the person drags across is kept as a picture.
key(mod .. " + S", "Desktop: Takes a picture of part of the screen", hl.dsp.exec_cmd(home .. "/start-shot"))
key("PRINT", "Desktop: Takes a picture of part of the screen", hl.dsp.exec_cmd(home .. "/start-shot"))

-- Copy, paste, cut, select all and undo on Super, as on a Mac. The window in
-- use is sent the keys it already knows: Ctrl and the letter. A terminal is
-- sent Ctrl + Shift for copy, paste and select all, and nothing for cut and
-- undo: there Ctrl + C stops what runs, Ctrl + Z puts it aside and Ctrl + X
-- starts a command of the program's own.
-- Which windows are terminals is said by the programs themselves, in their
-- files under /usr/share/applications. A window's class is such a file's
-- name, or the class the file gives. The files are read once for each class
-- not seen before, as text.
local known = {}
local function terminals()
    local found, says, class = {}, {}, {}
    local read = io.popen("grep -sHE '^(Categories=.*TerminalEmulator|StartupWMClass=)' /usr/share/applications/*.desktop")
    if not read then
        return found
    end
    for line in read:lines() do
        local file, field, value = line:match("^.*/([^/]+)%.desktop:(%a+)=(.*)$")
        if field == "Categories" then
            says[file] = true
        elseif field then
            class[file] = value
        end
    end
    read:close()
    for file in pairs(says) do
        found[file:lower()] = true
        if class[file] then
            found[class[file]:lower()] = true
        end
    end
    return found
end
local function in_terminal()
    local window = hl.get_active_window()
    local class = window and window.class
    if type(class) ~= "string" or class == "" then
        return false
    end
    class = class:lower()
    -- A terminal command the person made an app of is the desktop's own
    -- window with a terminal in it. Its folder is named "cmd-" and more.
    if class:sub(1, 22) == "dev.colibrium.app.cmd-" then
        return true
    end
    if known[class] == nil then
        known[class] = terminals()[class] == true
    end
    return known[class]
end
-- Down and up are sent apart. Sent as one press, the key sometimes stayed
-- held: https://github.com/hyprwm/Hyprland/discussions/14099
local function sent(mods, name)
    hl.dispatch(hl.dsp.send_key_state({ mods = mods, key = name, state = "down" }))
    hl.timer(function()
        hl.dispatch(hl.dsp.send_key_state({ mods = mods, key = name, state = "up" }))
    end, { timeout = 50, type = "oneshot" })
end
local edits = {
    copy = { "C", "Copies what is selected", "CTRL SHIFT" },
    paste = { "V", "Pastes what was copied", "CTRL SHIFT" },
    cut = { "X", "Cuts what is selected" },
    all = { "A", "Selects everything", "CTRL SHIFT" },
    undo = { "Z", "Takes back the last change" },
}
-- The desktop's own checks call this too, since nothing can press Super for them.
function clbr_edit(what)
    local edit = edits[what]
    if not edit then
        return false
    end
    if not in_terminal() then
        sent("CTRL", edit[1])
    elseif edit[3] then
        sent(edit[3], edit[1])
    end
    return true
end
for _, what in ipairs({ "copy", "paste", "cut", "all", "undo" }) do
    key(mod .. " + " .. edits[what][1], "Editing: " .. edits[what][2], function()
        clbr_edit(what)
    end)
end

key(mod .. " + W", "Tiles: Closes the window", hl.dsp.window.close())
key(mod .. " + Q", "Tiles: Closes the window", hl.dsp.window.close())
key(mod .. " + F", "Tiles: Fills the screen with the window, or puts it back", hl.dsp.window.fullscreen({ mode = "fullscreen" }))

-- The keys below follow Omarchy's layout.
local sides = { { "LEFT", "l", "left" }, { "RIGHT", "r", "right" }, { "UP", "u", "above" }, { "DOWN", "d", "below" } }
for _, side in ipairs(sides) do
    local arrow, direction, where = side[1], side[2], side[3]
    local to = (where == "left" or where == "right") and ("on the " .. where) or where
    key(mod .. " + " .. arrow, "Tiles: Goes to the window " .. to, hl.dsp.focus({ direction = direction }))
    key(mod .. " + SHIFT + " .. arrow, "Tiles: Swaps the window with the one " .. to, hl.dsp.window.swap({ direction = direction }))
end
key(mod .. " + J", "Tiles: Turns a split the other way", hl.dsp.layout("togglesplit"))
key(mod .. " + T", "Tiles: Lifts the window off the tiles, or puts it back", hl.dsp.window.float({ action = "toggle" }))

-- Popping a window out, as Omarchy does on the same key and at the same
-- size: it floats in the middle, above the others, and stays there on every
-- workspace. The same key puts it back where it was. On a small screen it
-- is made smaller, so that all of it shows.
-- In this compositor "float" and "pin" switch back and forth whatever they
-- are told, so what the window is now is read first.
local pop = { width = 1300, height = 900, edge = 40 }
-- A popped window says so itself, and what it was before: a tile, or lifted
-- off the tiles already. The compositor keeps that with the window, so it
-- outlasts these settings being read again.
local tiled, lifted = "clbr-pop", "clbr-pop-lifted"
-- Where a lifted window was, by address. This is gone when the settings are
-- read again, and then the window stays where it is.
local places = {}
local function says(window, tag)
    local tags = window.tags
    if type(tags) == "string" then
        tags = { tags }
    end
    if type(tags) ~= "table" then
        return false
    end
    for _, has in pairs(tags) do
        -- A tag a rule gave ends in a star.
        if has == tag or has == tag .. "*" then
            return true
        end
    end
    return false
end
local function fits(most, screen, scale)
    if type(screen) ~= "number" or type(scale) ~= "number" or scale <= 0 then
        return most
    end
    return math.max(200, math.min(most, math.floor(screen / scale) - 2 * pop.edge))
end
-- The desktop's own checks call this too, since nothing can press Super for them.
function clbr_pop()
    local window = hl.get_active_window()
    if not window or not window.mapped or (tonumber(window.fullscreen) or 0) > 0 then
        return false
    end
    local at = "address:" .. window.address
    local was = says(window, tiled) and tiled or says(window, lifted) and lifted
    if was then
        local place = places[window.address]
        places[window.address] = nil
        hl.dispatch(hl.dsp.window.tag({ tag = "-" .. was, window = at }))
        if window.pinned then
            hl.dispatch(hl.dsp.window.pin({ window = at }))
        end
        if not window.floating then
            return true
        end
        if was == tiled then
            hl.dispatch(hl.dsp.window.float({ action = "toggle", window = at }))
        elseif place then
            hl.dispatch(hl.dsp.window.resize({ x = place.size.x, y = place.size.y, window = at }))
            hl.dispatch(hl.dsp.window.move({ x = place.at.x, y = place.at.y, window = at }))
        end
        return true
    end
    -- A window that stays on every workspace without having been popped is a
    -- program the sidebar shows, and one on a workspace of the desktop's own
    -- waits there for its tab. Both stay where the sidebar keeps them.
    local workspace = window.workspace
    if window.pinned or (workspace and workspace.special) then
        return false
    end
    if window.floating then
        if type(window.at) == "table" and type(window.size) == "table" then
            places[window.address] = { at = window.at, size = window.size }
        end
        hl.dispatch(hl.dsp.window.tag({ tag = "+" .. lifted, window = at }))
    else
        hl.dispatch(hl.dsp.window.tag({ tag = "+" .. tiled, window = at }))
        hl.dispatch(hl.dsp.window.float({ action = "toggle", window = at }))
    end
    local monitor = window.monitor or hl.get_active_monitor()
    local width, height = pop.width, pop.height
    if monitor then
        width = fits(width, monitor.width, monitor.scale)
        height = fits(height, monitor.height, monitor.scale)
    end
    hl.dispatch(hl.dsp.window.resize({ x = width, y = height, window = at }))
    hl.dispatch(hl.dsp.window.center({ window = at }))
    hl.dispatch(hl.dsp.window.pin({ window = at }))
    hl.dispatch(hl.dsp.window.alter_zorder({ mode = "top", window = at }))
    return true
end
key(mod .. " + O", "Tiles: Pops the window out to the middle, or puts it back", function()
    clbr_pop()
end)

-- Minus and equals resize sideways. Add Shift to resize up and down.
local minus, equals = "code:20", "code:21"
local function size(x, y)
    return hl.dsp.window.resize({ x = x, y = y, relative = true })
end
key(mod .. " + " .. minus, "Tiles: Makes the window narrower", size(-100, 0), { repeating = true })
key(mod .. " + " .. equals, "Tiles: Makes the window wider", size(100, 0), { repeating = true })
key(mod .. " + SHIFT + " .. minus, "Tiles: Makes the window shorter", size(0, -100), { repeating = true })
key(mod .. " + SHIFT + " .. equals, "Tiles: Makes the window taller", size(0, 100), { repeating = true })

-- Hold Super and drag: left button moves a window, right button resizes it.
key(mod .. " + mouse:272", "Tiles: Moves the window while dragged", hl.dsp.window.drag(), { mouse = true })
key(mod .. " + mouse:273", "Tiles: Resizes the window while dragged", hl.dsp.window.resize(), { mouse = true })

-- Number keys 1 to 0 are workspaces 1 to 10.
for workspace = 1, 10 do
    local number = "code:" .. (workspace + 9)
    key(mod .. " + " .. number, "Workspaces: Shows workspace " .. workspace, hl.dsp.focus({ workspace = workspace }))
    key(mod .. " + SHIFT + " .. number, "Workspaces: Moves the window to workspace " .. workspace, hl.dsp.window.move({ workspace = workspace }))
end
key(mod .. " + TAB", "Workspaces: Shows the next workspace", hl.dsp.focus({ workspace = "m+1" }))
key(mod .. " + SHIFT + TAB", "Workspaces: Shows the workspace before", hl.dsp.focus({ workspace = "m-1" }))

-- The keyboard's volume keys change the output in use, in steps of 5% and
-- never past 100%. They work while the screen is locked too.
local sound = "wpctl set-volume -l 1 @DEFAULT_AUDIO_SINK@ "
key("XF86AudioRaiseVolume", "Sound: Turns the volume up", hl.dsp.exec_cmd(sound .. "5%+"), { locked = true, repeating = true })
key("XF86AudioLowerVolume", "Sound: Turns the volume down", hl.dsp.exec_cmd(sound .. "5%-"), { locked = true, repeating = true })
key("XF86AudioMute", "Sound: Mutes the sound, or brings it back", hl.dsp.exec_cmd("wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle"), { locked = true })
key(mod .. " + ESCAPE", "Desktop: Ends the session", hl.dsp.exit())

-- What the person keeps in Shortcuts, one to a line with a tab in the
-- middle. The lines are read as text, never run.
--   SUPER + B<tab>=SUPER + SHIFT + B   one of the shortcuts above, given other keys
--   SUPER + E<tab>gallery               one of the person's, and what it opens
-- Keys are checked letter by letter before anything is bound.
local function usable(keys)
    return type(keys) == "string" and keys:match("^[A-Z]+[A-Za-z0-9_: +]*$") ~= nil and #keys <= 60
end
local kept = {}
local added = io.open(choices .. "/keys")
if added then
    for line in added:lines() do
        local keys, rest = line:match("^([^\t]+)\t([^\t]+)$")
        if keys then
            kept[#kept + 1] = { keys, rest }
        end
    end
    added:close()
end
for _, line in ipairs(kept) do
    local to = line[2]:match("^=(.+)$")
    if to and usable(to) then
        for _, entry in ipairs(desk) do
            if entry.from == line[1] then
                entry.now = to
            end
        end
    end
end
for _, entry in ipairs(desk) do
    hl.bind(entry.now, entry.dispatcher, entry.options)
end
-- The desktop calls this when the person gives one of the shortcuts above
-- other keys, or its own again: `from` is the keys it has in this file.
-- All of them are bound again, so they stay in the order of this file.
function clbr_move(from, to)
    if type(from) ~= "string" or not usable(to) then
        return false
    end
    local found
    for _, entry in ipairs(desk) do
        if entry.from == from then
            found = entry
        elseif written(entry.now) == written(to) then
            return false
        end
    end
    if not found then
        return false
    end
    for _, entry in ipairs(desk) do
        hl.unbind(entry.now)
    end
    found.now = to
    for _, entry in ipairs(desk) do
        hl.bind(entry.now, entry.dispatcher, entry.options)
    end
    return true
end

-- A shortcut of the person's can only open something: the command is built
-- here, from the name of an app or a program. The desktop calls this for a
-- shortcut added while it runs.
function clbr_key(keys, opens)
    if not usable(keys) or type(opens) ~= "string" or #opens > 200 then
        return false
    end
    local command
    if opens:match("^[a-z0-9-]+$") then
        command = home .. "/start-app " .. opens
    elseif opens:match("^[%w][%w%._%+@-]*%.desktop$") then
        command = home .. "/app --open " .. opens
    else
        return false
    end
    hl.bind(keys, hl.dsp.exec_cmd(command), { description = "Yours: @" .. opens })
    return true
end
for _, line in ipairs(kept) do
    if not line[2]:match("^=") then
        clbr_key(line[1], line[2])
    end
end

-- While Shortcuts reads the keys of a new shortcut, none of the shortcuts
-- above runs: the keys reach its window instead, so it can say what they
-- already do. That ends at a key it took, at Escape, when another window
-- takes the keyboard, and after ten seconds whatever the app does.
local reading = "clbr-keys"
local function heard()
    if hl.get_current_submap() == reading then
        hl.dispatch(hl.dsp.submap("reset"))
    end
end
hl.define_submap(reading, function()
    hl.bind("ESCAPE", heard, { non_consuming = true })
end)
hl.on("window.active", heard)
local limit
-- The desktop calls these two, with the process whose window asks.
function clbr_keys_read(asking)
    local window = hl.get_active_window()
    if type(asking) ~= "number" or not window or window.pid ~= asking then
        return false
    end
    if limit then
        limit:set_enabled(false)
    end
    hl.dispatch(hl.dsp.submap(reading))
    limit = hl.timer(heard, { timeout = 10000, type = "oneshot" })
    return true
end
function clbr_keys_heard()
    heard()
end
