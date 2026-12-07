-- The Rust caller sets the owner PID and app ID before registering this policy.
-- Register one set of listeners per Hyprland configuration lifetime.
if altumflow_popup_dismissal_registered then return end
altumflow_popup_dismissal_registered = true

local popup
hl.on("window.open", function(window)
    if window.pid == altumflow_popup_owner and window.class == altumflow_popup_class then
        popup = window
    end
end)
hl.on("window.close", function(window)
    if popup and popup.stable_id == window.stable_id then
        popup = nil
    end
end)

local function dismiss(window)
    local id = window.stable_id
    -- Let the original click or focus dispatch finish before closing the popup.
    hl.timer(function()
        if popup and popup.stable_id == id then
            hl.dispatch(hl.dsp.window.close({ window = popup }))
        end
    end, { type = "oneshot", timeout = 1 })
end

local function outside_click()
    local window = popup
    local cursor = window and window.visible and hl.get_cursor_pos()
    if cursor and (cursor.x < window.at.x or cursor.y < window.at.y
        or cursor.x >= window.at.x + window.size.x or cursor.y >= window.at.y + window.size.y) then
        dismiss(window)
    end
end

-- These bindings leave the click available to the application underneath.
for _, button in ipairs({ 272, 273, 274 }) do
    hl.bind("mouse:" .. button, outside_click, { non_consuming = true, ignore_mods = true })
end

-- Hyprland's eFocusReason values for explicit focus and workspace switches.
local explicit_switch = {
    [2] = true, [4] = true, [8] = true,
    [256] = true, [512] = true, [1024] = true, [2048] = true, [4096] = true,
}
hl.on("window.active", function(active, reason)
    if not explicit_switch[reason] then return end
    local window = popup
    if window and (not active or active.stable_id ~= window.stable_id) then
        dismiss(window)
    end
end)
