-- Run from the repository root with lua tests/hyprland-popup-dismissal.lua.
local listeners, buttons, timers = {}, {}, {}
local cursor, closes, resize_on_border = {}, 0, true
local windows = {}

hl = {
    on = function(event, callback) listeners[event] = callback end,
    bind = function(key, callback) buttons[key] = callback end,
    get_cursor_pos = function() return cursor end,
    get_windows = function() return windows end,
    get_config = function(key)
        return ({
            ["general.resize_on_border"] = resize_on_border,
            ["general.border_size"] = 2,
            ["general.extend_border_grab_area"] = 15,
        })[key]
    end,
    timer = function(callback) table.insert(timers, callback) end,
    dispatch = function(action) action() end,
    dsp = { window = {
        close = function() return function() closes = closes + 1 end end,
        float = function(options) return function() options.window.floating = true end end,
        pin = function(options)
            return function() options.window.pinned = not options.window.pinned end
        end,
    } },
}

local policy = { owner = 1, class = "io.github.harryxu.Altumflow", auto_dismiss = true, pinned = false }
altumflow_popup_pin_policy = policy
-- Hyprland still has the dismissal-only policy after upgrading Altumflow.
altumflow_popup_dismissal_registered = true
altumflow_popup_owner = policy.owner
dofile("src/hyprland_popup.lua")
assert(type(policy.apply_pin) == "function", "legacy registration must not block pinning")
assert(altumflow_popup_owner == nil, "legacy listeners must ignore new popups")

local popup = {
    pid = policy.owner,
    class = policy.class,
    stable_id = 10,
    pinned = false,
    visible = true,
    at = { x = 100, y = 100 },
    size = { x = 520, y = 508 },
}
windows = { popup }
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

listeners["window.active"](nil, 2)
assert(#timers == 1, "an explicit focus switch should schedule dismissal")
policy.pinned = true
assert(policy.apply_pin() and popup.floating and popup.pinned)
click(272, 650, 340)
assert(closes == 3, "a pinned popup should survive an outside click and a queued dismissal")
listeners["window.active"](nil, 2)
assert(#timers == 0, "an explicit focus switch should leave a pinned popup open")

policy.pinned = false
assert(policy.apply_pin() and not popup.pinned)
click(272, 650, 340)
assert(closes == 4, "unpinning should restore outside-click dismissal")
listeners["window.active"](nil, 2)
assert(#timers == 1, "unpinning should restore dismissal on an explicit focus switch")

policy.pinned = true
listeners["window.close"](popup)
popup.pinned = false
listeners["window.open"](popup)
assert(popup.pinned, "opening a new popup should apply the saved pin")

policy.auto_dismiss = false
policy.pinned = false
assert(policy.apply_pin())
click(272, 650, 340)
assert(closes == 4, "unpinning should respect the auto-dismiss override")
print("Hyprland popup dismissal checks passed")
