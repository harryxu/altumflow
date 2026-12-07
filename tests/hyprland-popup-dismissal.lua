-- Run from the repository root with lua tests/hyprland-popup-dismissal.lua.
local listeners, buttons, timers = {}, {}, {}
local cursor, closes, resize_on_border = {}, 0, true

hl = {
    on = function(event, callback) listeners[event] = callback end,
    bind = function(key, callback) buttons[key] = callback end,
    get_cursor_pos = function() return cursor end,
    get_config = function(key)
        return ({
            ["general.resize_on_border"] = resize_on_border,
            ["general.border_size"] = 2,
            ["general.extend_border_grab_area"] = 15,
        })[key]
    end,
    timer = function(callback) table.insert(timers, callback) end,
    dispatch = function() closes = closes + 1 end,
    dsp = { window = { close = function(options) return options end } },
}

altumflow_popup_owner = 1
altumflow_popup_class = "io.github.harryxu.Altumflow"
dofile("src/hyprland_popup.lua")

local popup = {
    pid = altumflow_popup_owner,
    class = altumflow_popup_class,
    stable_id = 10,
    visible = true,
    at = { x = 100, y = 100 },
    size = { x = 520, y = 508 },
}
listeners["window.open"](popup)

local function click(button, x, y)
    cursor = { x = x, y = y }
    buttons["mouse:" .. button]()
    for _, callback in ipairs(timers) do callback() end
    timers = {}
end

click(272, 635, 340)
assert(closes == 0, "a press in the Hyprland resize area dismissed the popup")
click(272, 650, 340)
assert(closes == 1, "an outside press should dismiss the popup")
click(273, 622, 340)
assert(closes == 2, "a right click outside the popup should dismiss it")

resize_on_border = false
click(272, 624, 612)
assert(closes == 2, "a press in the GPUI Kit resize area dismissed the popup")
click(272, 635, 340)
assert(closes == 3, "a disabled Hyprland resize area should count as outside")
print("Hyprland popup dismissal checks passed")
