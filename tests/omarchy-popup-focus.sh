#!/usr/bin/env bash
# Run in an Omarchy Hyprland session with foot installed.
set -euo pipefail

mode="${1:-auto-hide}"
app="$(realpath "${2:-target/release/altumflow}")"
runtime="$(mktemp -d)"
display="$WAYLAND_DISPLAY"
[[ "$display" = /* ]] || display="$XDG_RUNTIME_DIR/$display"
ln -s "$XDG_RUNTIME_DIR/hypr" "$runtime/hypr"
run=(env -u ALTUMFLOW_KEEP_POPUP_OPEN ALTUMFLOW_NO_PORTAL=1 ALTUMFLOW_TRACE=1
    "XDG_RUNTIME_DIR=$runtime" "WAYLAND_DISPLAY=$display")
case "$mode" in
    auto-hide) ;;
    keep-open) run+=(ALTUMFLOW_KEEP_POPUP_OPEN=1) ;;
    *) exit 2 ;;
esac
run+=("$app")
class="altumflow-focus-fixture-$$"
foot --app-id "$class" -- sleep 45 >"$runtime/foot.log" 2>&1 &
fixture_pid=$!
app_pid=

cleanup() {
    if [[ -n "$app_pid" ]]; then
        "${run[@]}" quit || true
        wait "$app_pid" || true
    fi
    kill "$fixture_pid" 2>/dev/null || true
    wait "$fixture_pid" 2>/dev/null || true
    rm -f "$runtime/altumflow.log" "$runtime/foot.log" "$runtime/hypr" "$runtime/altumflow/${display##*/}/lock"
    rmdir "$runtime/altumflow/${display##*/}" "$runtime/altumflow" "$runtime" 2>/dev/null || true
}
trap cleanup EXIT

await_condition() {
    local description="$1"
    shift
    for ((i=0; i<120; i++)); do
        if "$@"; then return; fi
        sleep .05
    done
    echo "$description" >&2
    cat "$runtime/altumflow.log" >&2
    return 1
}

fixture_focused() {
    hyprctl -j activewindow | jq -e --arg class "$class" '.class == $class' >/dev/null
}

app_pids() {
    printf '%s\n' "$app_pid"
    pgrep -P "$app_pid" 2>/dev/null || true
}

popup_focused() {
    local pids
    pids="$(app_pids | jq -R 'tonumber' | jq -s '.')"
    hyprctl -j activewindow | jq -e --argjson pids "$pids" '.pid as $p | $pids | index($p) != null' >/dev/null
}

popup_hidden() {
    local pids
    pids="$(app_pids | jq -R 'tonumber' | jq -s '.')"
    hyprctl -j clients | jq -e --argjson pids "$pids" 'all(.[]; (.pid as $p | $pids | index($p)) == null)' >/dev/null
}

await_condition "The fixture window did not open" fixture_focused
"${run[@]}" translate >"$runtime/altumflow.log" 2>&1 &
app_pid=$!
await_condition "The first popup did not get focus" popup_focused
first="$(hyprctl repl 'hl.get_active_window().stable_id')"

hyprctl dispatch "hl.dsp.focus({ window = \"class:$class\" })" >/dev/null
await_condition "The fixture window did not get focus" fixture_focused
if [[ "$mode" == auto-hide ]]; then
    await_condition "The popup stayed open after losing focus" popup_hidden
else
    sleep .2
    if popup_hidden; then
        echo "The popup closed with keep-open enabled" >&2
        exit 1
    fi
fi

"${run[@]}" translate
await_condition "The second activation did not focus the popup" popup_focused
if [[ "$mode" == keep-open ]]; then
    test "$(hyprctl repl 'hl.get_active_window().stable_id')" = "$first"
fi
echo "$mode: the shortcut focused the translation popup"
