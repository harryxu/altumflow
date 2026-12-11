-- Run from the repository root with lua tests/hyprland-popup-dismissal.lua.
local listeners, buttons, timers = {}, {}, {}
local cursor, closes, moves, resize_on_border = {}, 0, 0, true
local windows = {}
local monitors = {
    { x = 0, y = 0, width = 1920, height = 1080, scale = 1, transform = 0, enabled = true },
    { x = 1920, y = 0, width = 3840, height = 2160, scale = 2, transform = 0, enabled = true },
}

hl = {
    on = function(event, callback) listeners[event] = callback end,
    bind = function(key, callback) buttons[key] = callback end,
    get_cursor_pos = function() return cursor end,
    get_windows = function() return windows end,
    get_monitors = function() return monitors end,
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
        move = function(options)
            return function()
                moves = moves + 1
                assert(options.relative == false, "position restore must use absolute coordinates")
                options.window.at = { x = options.x, y = options.y }
            end
        end,
        pin = function(options)
            return function() options.window.pinned = not options.window.pinned end
        end,
    } },
}

local policy = { owner = 1, class = "io.github.harryxu.Altumflow", auto_dismiss = true, pinned = false }
altumflow_popup_policy = policy
-- Hyprland still has legacy policies after upgrading Altumflow.
altumflow_popup_dismissal_registered = true
altumflow_popup_owner = policy.owner
altumflow_popup_pin_policy = { owner = policy.owner, auto_dismiss = true }
dofile("src/hyprland_popup.lua")
assert(type(policy.apply_pin) == "function", "legacy registration must not block pinning")
assert(altumflow_popup_owner == nil, "legacy listeners must ignore new popups")
assert(altumflow_popup_pin_policy.owner == nil, "legacy pin listeners must ignore new popups")

local popup = {
    pid = policy.owner,
    class = policy.class,
    stable_id = 10,
    floating = true,
    pinned = false,
    visible = true,
    at = { x = 100, y = 100 },
    size = { x = 520, y = 508 },
}
windows = { popup }
listeners["window.open"](popup)
assert(moves == 0, "first popup open should remain centered")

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

-- Dragging the popup onto the second scaled monitor and closing remembers its absolute position.
popup.at = { x = 2240, y = 180 }
policy.pinned = true
listeners["window.close"](popup)
assert(policy.last_position and policy.last_position.x == 2240 and policy.last_position.y == 180,
    "closing a floating popup should record its last absolute position")

popup.pinned = false
popup.at = { x = 700, y = 286 }
listeners["window.open"](popup)
assert(popup.pinned, "opening a new popup should apply the saved pin")
assert(moves == 1 and popup.at.x == 2240 and popup.at.y == 180,
    "reopening the popup should restore its last absolute position")

-- Removing the second monitor should fall back to centered instead of moving off-screen.
listeners["window.close"](popup)
monitors = {
    { x = 0, y = 0, width = 1920, height = 1080, scale = 1, transform = 0, enabled = true },
}
popup.at = { x = 700, y = 286 }
listeners["window.open"](popup)
assert(moves == 1 and popup.at.x == 700 and popup.at.y == 286,
    "reopening should stay centered when the saved position is no longer visible")

policy.auto_dismiss = false
policy.pinned = false
assert(policy.apply_pin())
click(272, 650, 340)
assert(closes == 4, "unpinning should respect the auto-dismiss override")

-- A restarted UI worker in the same daemon session updates policy.owner while keeping policy.session.
monitors = {
    { x = 0, y = 0, width = 1920, height = 1080, scale = 1, transform = 0, enabled = true },
    { x = 1920, y = 0, width = 3840, height = 2160, scale = 2, transform = 0, enabled = true },
}
policy.session = 500
policy.owner = 501
popup.pid = 501
popup.at = { x = 2240, y = 180 }
listeners["window.close"](popup)
assert(policy.last_position and policy.last_position.x == 2240 and policy.last_position.y == 180)
-- Simulate a fresh UI worker (pid 502) in the same daemon session (session 500).
policy.owner = 502
local restarted_popup = {
    pid = 502,
    class = policy.class,
    stable_id = 11,
    floating = true,
    pinned = false,
    visible = true,
    at = { x = 700, y = 286 },
    size = { x = 520, y = 508 },
}
windows = { restarted_popup }
listeners["window.open"](restarted_popup)
assert(moves == 2 and restarted_popup.at.x == 2240 and restarted_popup.at.y == 180,
    "a restarted UI worker in the same daemon session should restore the saved position")
print("Hyprland popup checks passed")
