-- Existing sessions can retain listeners from an older Altumflow process.
-- Clear their owner so they ignore new popups.
altumflow_popup_owner = nil
altumflow_popup_auto_dismiss = false
if altumflow_popup_pin_policy then
    altumflow_popup_pin_policy.owner = nil
    altumflow_popup_pin_policy.auto_dismiss = false
end

local policy = altumflow_popup_policy
if policy.apply_pin then return end

local popup

local function is_popup(window)
    return window.pid == policy.owner and window.class == policy.class
end

local function monitor_area(monitor)
    if not monitor or not monitor.width or not monitor.height then return nil end
    local scale = monitor.scale or 1
    if scale <= 0 then scale = 1 end
    local width = math.floor(monitor.width / scale)
    local height = math.floor(monitor.height / scale)
    if (monitor.transform or 0) % 2 == 1 then
        width, height = height, width
    end
    return {
        x = monitor.x or 0,
        y = monitor.y or 0,
        width = width,
        height = height,
    }
end

local function is_visible_on_monitors(pos, size)
    if not hl.get_monitors then return true end
    local monitors = hl.get_monitors()
    if not monitors or #monitors == 0 then return true end
    local width = (size and size.x and size.x > 0) and size.x or 1
    local height = (size and size.y and size.y > 0) and size.y or 1
    local min_overlap_x = math.min(width, 64)
    local min_overlap_y = math.min(height, 64)
    for _, monitor in ipairs(monitors) do
        if monitor.enabled ~= false then
            local area = monitor_area(monitor)
            if area then
                local overlap_x = math.min(pos.x + width, area.x + area.width) - math.max(pos.x, area.x)
                local overlap_y = math.min(pos.y + height, area.y + area.height) - math.max(pos.y, area.y)
                if overlap_x >= min_overlap_x and overlap_y >= min_overlap_y then
                    return true
                end
            end
        end
    end
    return false
end

local function record_position(window)
    if not window or not window.floating then return end
    if not window.at or window.at.x == nil or window.at.y == nil then return end
    policy.last_position = { x = window.at.x, y = window.at.y }
end

local function restore_position(window)
    local pos = policy.last_position
    if not pos or not window or not window.floating then return end
    if not is_visible_on_monitors(pos, window.size) then return end
    hl.dispatch(hl.dsp.window.move({
        x = pos.x,
        y = pos.y,
        relative = false,
        window = window,
    }))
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
        restore_position(window)
    end
end)
hl.on("window.close", function(window)
    if popup and popup.stable_id == window.stable_id then
        record_position(window)
        popup = nil
    elseif is_popup(window) then
        record_position(window)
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
