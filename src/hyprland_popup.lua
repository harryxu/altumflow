-- Existing sessions can retain the dismissal-only listeners from an older
-- Altumflow process. Clear their owner so they ignore new popups.
altumflow_popup_owner = nil
altumflow_popup_auto_dismiss = false

local policy = altumflow_popup_pin_policy
if policy.apply_pin then return end

local popup

local function is_popup(window)
    return window.pid == policy.owner and window.class == policy.class
end

local function apply_pin(window)
    local pinned = policy.pinned
    if pinned and not window.floating then
        hl.dispatch(hl.dsp.window.float({ action = "set", window = window }))
    end
    if window.pinned ~= pinned then
        hl.dispatch(hl.dsp.window.pin({ window = window }))
    end
    return window.pinned == pinned
end

function policy.apply_pin()
    -- The popup can already exist if Hyprland reloaded its Lua configuration.
    for _, window in ipairs(hl.get_windows()) do
        if is_popup(window) then
            popup = window
            return apply_pin(window)
        end
    end
    return false
end

hl.on("window.open", function(window)
    if is_popup(window) then
        popup = window
        if policy.pinned then apply_pin(window) end
    end
end)
hl.on("window.close", function(window)
    if popup and popup.stable_id == window.stable_id then
        popup = nil
    end
end)

local function dismiss(window)
    if not policy.auto_dismiss or policy.pinned or not is_popup(window) then return end
    local id = window.stable_id
    -- Let the original click or focus dispatch finish before closing the popup.
    hl.timer(function()
        if policy.auto_dismiss and not policy.pinned
            and popup and popup.stable_id == id and is_popup(popup) then
            hl.dispatch(hl.dsp.window.close({ window = popup }))
        end
    end, { type = "oneshot", timeout = 1 })
end

local function outside_click(button)
    local window = popup
    local cursor = window and window.visible and hl.get_cursor_pos()
    if not cursor then return end

    local left, top = window.at.x, window.at.y
    local right, bottom = left + window.size.x, top + window.size.y
    if button == 272 then
        -- GPUI Kit's resize band extends 4 logical pixels past the window geometry.
        local resize_margin = 4
        if hl.get_config("general.resize_on_border") then
            local border = hl.get_config("general.border_size")
            local extension = hl.get_config("general.extend_border_grab_area")
            resize_margin = math.max(resize_margin, border + extension)
        end
        if cursor.x >= left - resize_margin and cursor.x <= right + resize_margin
            and cursor.y >= top - resize_margin and cursor.y <= bottom + resize_margin then
            return
        end
    end

    if cursor.x < left or cursor.y < top or cursor.x >= right or cursor.y >= bottom then
        dismiss(window)
    end
end

-- These bindings leave the click available to the application underneath.
for _, button in ipairs({ 272, 273, 274 }) do
    hl.bind("mouse:" .. button, function() outside_click(button) end,
        { non_consuming = true, ignore_mods = true })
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
