#!/usr/bin/env bash
# Run in an Omarchy Hyprland session with no persistent Altumflow window rule.
set -euo pipefail

app="$(realpath "${1:-target/release/altumflow}")"
runtime="$(mktemp -d)"
display="$WAYLAND_DISPLAY"
[[ "$display" = /* ]] || display="$XDG_RUNTIME_DIR/$display"
ln -s "$XDG_RUNTIME_DIR/hypr" "$runtime/hypr"
run=(env ALTUMFLOW_NO_PORTAL=1 ALTUMFLOW_TRACE=1 "XDG_RUNTIME_DIR=$runtime" "WAYLAND_DISPLAY=$display" "$app")
"${run[@]}" translate >"$runtime/altumflow.log" 2>&1 &
pid=$!

cleanup() {
    "${run[@]}" quit || true
    wait "$pid" || true
    rm -f "$runtime/altumflow.log" "$runtime/hypr" "$runtime/altumflow/${display##*/}/lock"
    rmdir "$runtime/altumflow/${display##*/}" "$runtime/altumflow" "$runtime" 2>/dev/null || true
}
trap cleanup EXIT

app_pids() {
    printf '%s\n' "$pid"
    pgrep -P "$pid" 2>/dev/null || true
}

popup() {
    local pids
    pids="$(app_pids | jq -R 'tonumber' | jq -s '.')"
    hyprctl -j clients | jq -c --argjson pids "$pids" \
        'first(.[] | select((.pid as $p | $pids | index($p)) and .class == "io.github.harryxu.Altumflow") | {address, floating, at, size})'
}

await_popup() {
    local window
    for ((i=0; i<180; i++)); do
        window="$(popup)"
        if [[ -n "$window" ]]; then
            printf '%s\n' "$window"
            return
        fi
        sleep .05
    done
    cat "$runtime/altumflow.log" >&2
    return 1
}

initial="$(await_popup)"
echo "Initial popup: $initial"
address="$(jq -r .address <<<"$initial")"
[[ "$address" =~ ^0x[[:xdigit:]]+$ ]]
if ! jq -e .floating <<<"$initial" >/dev/null; then
    echo "Expected a floating popup" >&2
    exit 1
fi

hyprctl dispatch "hl.dsp.window.resize({ window = \"address:$address\", x = 420, y = 540, relative = false })" >/dev/null
hyprctl dispatch "hl.dsp.window.move({ window = \"address:$address\", x = 160, y = 120, relative = false })" >/dev/null
for ((i=0; i<30; i++)); do
    resized="$(popup)"
    if jq -e '.size == [420,540] and .at == [160,120]' <<<"$resized" >/dev/null; then break; fi
    sleep .05
done
jq -e '.size == [420,540] and .at == [160,120]' <<<"$resized" >/dev/null
sleep .25
hyprctl dispatch "hl.dsp.window.close({ window = \"address:$address\" })" >/dev/null
for ((i=0; i<30; i++)); do
    [[ -n "$(popup)" ]] || break
    sleep .05
done
test -z "$(popup)"

"${run[@]}" translate
reopened="$(await_popup)"
echo "Reopened popup: $reopened"
jq -e '.floating and .size == [420,540] and .at == [160,120]' <<<"$reopened" >/dev/null
