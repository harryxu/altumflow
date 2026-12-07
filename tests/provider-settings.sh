#!/usr/bin/env bash
# Run in a disposable Sway session with a mouse or virtual pointer, wtype, jq, ripgrep, grim, and tesseract.
set -euo pipefail

app="$(realpath "${1:-target/release/altumflow}")"
fixture="$(mktemp -d)"
display="$WAYLAND_DISPLAY"
[[ "$display" = /* ]] || display="$XDG_RUNTIME_DIR/$display"
mkdir "$fixture/bin" "$fixture/runtime"
chmod 700 "$fixture/runtime"
cat >"$fixture/bin/curl" <<'SCRIPT'
#!/bin/bash
cat >/dev/null
printf '%s' '{"data":{"translations":[{"translatedText":"Confirmed cloud result"}]}}200'
SCRIPT
chmod +x "$fixture/bin/"*
run=(env -u ALTUMFLOW_KEEP_POPUP_OPEN "PATH=$fixture/bin:$PATH" "DBUS_SESSION_BUS_ADDRESS=unix:path=$fixture/no-session-bus" ALTUMFLOW_NO_PORTAL=1
    "XDG_RUNTIME_DIR=$fixture/runtime"
    "WAYLAND_DISPLAY=$display" "$app")

cleanup() {
    local status=$?
    "${run[@]}" quit || true
    wait "$pid" || true
    if ((status != 0)); then cat "$fixture/altumflow.log" >&2; fi
    rm -rf "$fixture"
}
"${run[@]}" translate >"$fixture/altumflow.log" 2>&1 &
pid=$!
trap cleanup EXIT

window() {
    swaymsg -r -t get_tree | jq -c --argjson pid "$pid" --arg app "$1" \
        'first(.. | objects | select(.pid == $pid and .app_id == $app))'
}
await_window() {
    local result
    for ((i=0; i<100; i++)); do
        result="$(window "$1")"
        if [[ -n "$result" ]]; then printf '%s\n' "$result"; return; fi
        sleep .05
    done
    echo "Window did not open: $1" >&2
    return 1
}
click() {
    swaymsg seat - cursor set "$1" "$2" >/dev/null
    sleep .1
    swaymsg seat - cursor press button1 >/dev/null
    swaymsg seat - cursor release button1 >/dev/null
}
screen_text() {
    local geometry
    geometry="$(jq -r '.rect | "\(.x),\(.y) \(.width)x\(.height)"' <<<"$1")"
    grim -g "$geometry" - | tesseract stdin stdout --psm 11 2>/dev/null
}

await_closed() {
    for ((i=0; i<100; i++)); do
        [[ -z "$(window "$1")" ]] && return
        sleep .05
    done
    echo "Window stayed open: $1" >&2
    return 1
}

popup_id=io.github.harryxu.Altumflow
popup="$(await_window "$popup_id")"
sleep .25
if screen_text "$popup" | rg -qi 'Google Translate|Microsoft Translator'; then
    echo "An unconfigured provider was visible" >&2
    exit 1
fi

read -r x y < <(jq -r '.rect | "\(.x + .width - 60) \(.y + 18)"' <<<"$popup")
click "$x" "$y"
settings="$(await_window "$popup_id.Settings")"
test "$(jq .id <<<"$settings")" != "$(jq .id <<<"$popup")"
test -n "$(window "$popup_id")"
sleep .25
wtype fixture-key
read -r x y < <(jq -r '.rect | "\(.x + 63) \(.y + 216)"' <<<"$settings")
click "$x" "$y"
for ((i=0; i<20; i++)); do
    rendered="$(screen_text "$settings")"
    if rg -qi 'Keyring unavailable' <<<"$rendered"; then break; fi
    sleep .1
done
if ! rg -qi 'Keyring unavailable' <<<"$rendered"; then
    printf '%s\n' "$rendered" >&2
    echo "Settings did not report that the key was saved for the session" >&2
    exit 1
fi

swaymsg "[con_id=$(jq .id <<<"$popup")] focus" >/dev/null
sleep .15
read -r x y < <(jq -r '.rect | "\(.x + 50) \(.y + 60)"' <<<"$popup")
click "$x" "$y"
wtype 'source text' -s 150 -k Return
for ((i=0; i<20; i++)); do
    rendered="$(screen_text "$popup")"
    if rg -qi 'Google Translate' <<<"$rendered" &&
        rg -qi 'Confirmed cloud result' <<<"$rendered"; then
        read -r x y < <(jq -r '.rect | "\(.x + .width - 26) \(.y + 18)"' <<<"$popup")
        click "$x" "$y"
        await_closed "$popup_id"
        test -n "$(window "$popup_id.Settings")"
        read -r x y < <(jq -r '.rect | "\(.x + .width - 27) \(.y + 18)"' <<<"$settings")
        click "$x" "$y"
        await_closed "$popup_id.Settings"
        exit 0
    fi
    sleep .1
done
printf '%s\n' "$rendered" >&2
echo "The configured provider and translated text did not appear" >&2
exit 1
