#!/usr/bin/env bash
# Run on an Omarchy host against a disposable Sway session.
set -euo pipefail

app="$(realpath "${1:-target/release/altumflow}")"
fixture="$(mktemp -d)"
cat >"$fixture/hyprctl" <<'SCRIPT'
#!/bin/sh
touch "$ALTUMFLOW_TEST_HYPRCTL_CALLED"
SCRIPT
chmod +x "$fixture/hyprctl"

run=(env "PATH=$fixture:$PATH" "ALTUMFLOW_TEST_HYPRCTL_CALLED=$fixture/called"
    ALTUMFLOW_NO_PORTAL=1 XDG_CURRENT_DESKTOP=Sway HYPRLAND_INSTANCE_SIGNATURE=stale "$app")
"${run[@]}" translate >"$fixture/altumflow.log" 2>&1 &
pid=$!

cleanup() {
    "${run[@]}" quit || true
    wait "$pid" || true
    rm -f "$fixture/hyprctl" "$fixture/called" "$fixture/altumflow.log"
    rmdir "$fixture"
}
trap cleanup EXIT

app_pids() {
    printf '%s\n' "$pid"
    pgrep -P "$pid" 2>/dev/null || true
}

for ((i=0; i<180; i++)); do
    pids="$(app_pids | jq -R 'tonumber' | jq -s '.')"
    if swaymsg -r -t get_tree | jq -e --argjson pids "$pids" \
        'any(.. | objects; (.pid as $p | $pids | index($p)) and .app_id == "io.github.harryxu.Altumflow")' >/dev/null; then
        echo "Translation popup opened on Sway"
        if [[ -e "$fixture/called" ]]; then
            echo "Sway activation unexpectedly attempted to use hyprctl" >&2
            exit 1
        fi
        exit 0
    fi
    sleep .05
done

cat "$fixture/altumflow.log" >&2
echo "Translation popup did not open on Sway" >&2
exit 1
