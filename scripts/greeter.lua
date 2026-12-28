-- The compositor for the screen before anyone is logged in. It shows one
-- thing, the desktop's login screen, and has no shortcut at all: nothing
-- can be opened from here. When the screen ends, so does the compositor.
local home = os.getenv("CLBR_HOME") or "/usr/lib/colibrium"
hl.monitor({ output = "", mode = "preferred", position = "auto", scale = 1 })
hl.config({
    general = { gaps_in = 0, gaps_out = 0, border_size = 0 },
    decoration = { rounding = 0, blur = { enabled = false }, shadow = { enabled = false } },
    animations = { enabled = false },
    misc = { disable_hyprland_logo = true, disable_splash_rendering = true, background_color = "rgb(000000)" },
    xwayland = { enabled = false },
    ecosystem = { no_update_news = true, no_donation_nag = true },
})
hl.on("hyprland.start", function()
    hl.exec_cmd("env GDK_BACKEND=wayland GSK_RENDERER=gl " .. home .. "/lock --login; hyprctl dispatch 'hl.dsp.exit()'")
end)
