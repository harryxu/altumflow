#!/usr/bin/env bash
# Run on a 1280x720 or larger output in a disposable Sway session.
# Requires a mouse or virtual pointer, wtype, jq, ripgrep, grim, tesseract, and wl-paste.
set -euo pipefail

app="$(realpath "${1:-target/release/altumflow}")"
fixture="$(mktemp -d)"
display="$WAYLAND_DISPLAY"
[[ "$display" = /* ]] || display="$XDG_RUNTIME_DIR/$display"
mkdir "$fixture/bin" "$fixture/runtime"
chmod 700 "$fixture/runtime"
cat >"$fixture/bin/curl" <<'SCRIPT'
#!/bin/bash
request="$(cat)"
case "${*: -1}" in
    https://www.bing.com/translator)
        printf '%s\n%s' '<div data-iid="translator.1"></div><script>var c={IG:"fixture"}; var params_AbusePreventionHelper=[12345,"fixture-token",3600000];</script>' 'https://www.bing.com/translator200'
        ;;
    https://www.bing.com/ttranslatev3\?*)
        printf 'bing\n' >>"$ALTUMFLOW_TEST_DIR/requests"
        printf '%s' '[{"translations":[{"text":"Bing fixture result"}]}]200'
        ;;
    */translate_a/single)
        printf 'free\n' >>"$ALTUMFLOW_TEST_DIR/requests"
        printf '%s' '[[["Confirmed free result","source text"]],null,"en"]200'
        ;;
    *)
        printf 'cloud\n' >>"$ALTUMFLOW_TEST_DIR/requests"
        if [[ "$request" == *updated* ]]; then
            printf '%s' '{"data":{"translations":[{"translatedText":"Updated cloud result"}]}}200'
        else
            printf '%s' '{"data":{"translations":[{"translatedText":"Confirmed cloud result"}]}}200'
        fi
        ;;
esac
SCRIPT
cat >"$fixture/bin/xdg-open" <<'SCRIPT'
#!/bin/bash
printf '%s\n' "$1" >"$ALTUMFLOW_TEST_DIR/opened-url"
SCRIPT
chmod +x "$fixture/bin/"*
run=(env ALTUMFLOW_KEEP_POPUP_OPEN=1 "PATH=$fixture/bin:$PATH" "DBUS_SESSION_BUS_ADDRESS=unix:path=$fixture/no-session-bus" ALTUMFLOW_NO_PORTAL=1
    "ALTUMFLOW_TEST_DIR=$fixture" "XDG_CONFIG_HOME=$fixture/config" "XDG_RUNTIME_DIR=$fixture/runtime"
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
click_window() {
    local x y
    read -r x y < <(jq -r --argjson dx "$2" --argjson dy "$3" '.rect | "\(.x + $dx) \(.y + $dy)"' <<<"$1")
    click "$x" "$y"
}
capture_window() {
    local geometry
    geometry="$(jq -r '.rect | "\(.x),\(.y) \(.width)x\(.height)"' <<<"$1")"
    grim -g "$geometry" -
}
screen_text() {
    capture_window "$1" | tesseract stdin stdout --psm 11 2>/dev/null
}
text_heights() {
    capture_window "$1" | tesseract stdin stdout --psm 11 tsv 2>/dev/null | awk -F '\t' '
        tolower($12) ~ /^s?ource$/ { source_height = $10 }
        tolower($12) == "confirmed" { result_height = $10 }
        END {
            if (!source_height || !result_height) exit 1
            print source_height, result_height
        }
    '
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

screen_text "$popup" | rg -qi 'No translation providers are configured'
click_window "$popup" "$(( $(jq .rect.width <<<"$popup") - 54 ))" 18
settings="$(await_window "$popup_id.Settings")"
test "$(jq .id <<<"$settings")" != "$(jq .id <<<"$popup")"
test -n "$(window "$popup_id")"
sleep .25
screen_text "$settings" | rg -qi 'Font size'
click_window "$settings" 65 102
sleep .2
# Keep the two independently focused windows from occluding each other's controls.
swaymsg "[con_id=$(jq .id <<<"$settings")] resize set width 640 px height 680 px" >/dev/null
swaymsg "[con_id=$(jq .id <<<"$settings")] move position 0 px 20 px" >/dev/null
swaymsg "[con_id=$(jq .id <<<"$popup")] move position 720 px 100 px" >/dev/null
sleep .2
settings="$(await_window "$popup_id.Settings")"
popup="$(await_window "$popup_id")"
click_window "$settings" 262 584
for ((i=0; i<100; i++)); do
    [[ -s "$fixture/opened-url" ]] && break
    sleep .05
done
rg -qx 'https://console.cloud.google.com/apis/credentials' "$fixture/opened-url"
click_window "$settings" 250 278
wtype fixture-key
click_window "$settings" 220 349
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
wtype 'source text'
sleep .2
if screen_text "$popup" | rg -qi 'Press Enter'; then
    echo "The empty result card showed a submission prompt" >&2
    exit 1
fi
test ! -e "$fixture/requests"
wtype -s 150 -k Return
for ((i=0; i<20; i++)); do
    rendered="$(screen_text "$popup")"
    if rg -qi 'Google Translate' <<<"$rendered" &&
        rg -qi 'Confirmed cloud result' <<<"$rendered"; then
        break
    fi
    sleep .1
done
if ! rg -qi 'Confirmed cloud result' <<<"$rendered"; then
    printf '%s\n' "$rendered" >&2
    echo "The configured provider and translated text did not appear" >&2
    exit 1
fi

# Select the first translated word using Shift-click and copy just that selection.
read -r word_x word_y word_width word_height < <(
    capture_window "$popup" | tesseract stdin stdout --psm 11 tsv 2>/dev/null |
        awk -F '\t' '$12 == "Confirmed" { print $7, $8, $9, $10 }'
)
read -r x y < <(jq -r '.rect | "\(.x) \(.y)"' <<<"$popup")
selection_y=$((y + word_y + word_height / 2))
click "$((x + word_x))" "$selection_y"
wtype -M shift -s 600 -m shift &
shift_pid=$!
sleep .15
click "$((x + word_x + word_width + 2))" "$selection_y"
wait "$shift_pid"
wtype -s 150 -M ctrl -k c -m ctrl
sleep .15
selection="$(wl-paste --no-newline)"
if ! [[ "$selection" =~ ^Confirmed[[:space:]]*$ ]]; then
    echo "Copy did not return the selected part of the translation" >&2
    exit 1
fi

# Reopening the provider card restores its result without sending the same text again.
click_window "$popup" 140 252
sleep .15
if screen_text "$popup" | rg -qi 'Confirmed cloud result'; then
    echo "The provider result stayed visible after collapsing" >&2
    exit 1
fi
click_window "$popup" 140 252
sleep .25
screen_text "$popup" | rg -qi 'Confirmed cloud result'
if [[ "$(cat "$fixture/requests")" != cloud ]]; then
    echo "Reopening the provider card sent another translation request" >&2
    exit 1
fi

before="$(text_heights "$popup")"
read -r source_before result_before <<<"$before"
swaymsg "[con_id=$(jq .id <<<"$settings")] focus" >/dev/null
click_window "$settings" 66 63
click_window "$settings" 370 185
sleep .15
jq -e '.font_size == 28' "$fixture/config/altumflow/appearance.json" >/dev/null
swaymsg "[con_id=$(jq .id <<<"$popup")] focus" >/dev/null
# Moving over the popup keeps the settings window from covering it on pointer-follow setups.
read -r x y < <(jq -r '.rect | "\(.x + 50) \(.y + 60)"' <<<"$popup")
swaymsg seat - cursor set "$x" "$y" >/dev/null
sleep .25
after="$(text_heights "$popup")"
read -r source_after result_after <<<"$after"
if ((source_after <= source_before || result_after <= result_before)); then
    echo "The font size did not increase for both texts" >&2
    exit 1
fi
test "$(wc -l <"$fixture/requests")" -eq 1

# Disabling a configured provider hides its result and blocks subsequent submissions.
swaymsg "[con_id=$(jq .id <<<"$settings")] focus" >/dev/null
click_window "$settings" 65 102
click_window "$settings" 596 122
swaymsg "[con_id=$(jq .id <<<"$popup")] focus" >/dev/null
click_window "$popup" 50 60
wtype -k Return
sleep .25
if screen_text "$popup" | rg -qi 'Google Translate|Confirmed cloud result'; then
    echo "The disabled provider was visible" >&2
    exit 1
fi
screen_text "$popup" | rg -qi 'No translation providers are enabled'
test "$(cat "$fixture/requests")" = cloud

# The free mode needs no key, and changing the mode of a disabled provider sends no requests.
swaymsg "[con_id=$(jq .id <<<"$settings")] focus" >/dev/null
click_window "$settings" 235 198
click_window "$settings" 234 276
sleep .2
rendered="$(screen_text "$settings")"
rg -qi 'Free Google Translate' <<<"$rendered"
if rg -qi 'Save API key|Set up Google Cloud' <<<"$rendered"; then
    echo "Cloud configuration was visible in free mode" >&2
    exit 1
fi
jq -e '.enabled == false and .mode == "free"' "$fixture/config/altumflow/google.json" >/dev/null
test "$(cat "$fixture/requests")" = cloud

click_window "$settings" 596 122
swaymsg "[con_id=$(jq .id <<<"$popup")] focus" >/dev/null
for ((i=0; i<20; i++)); do
    rendered="$(screen_text "$popup")"
    if rg -qi 'Confirmed free result' <<<"$rendered"; then break; fi
    sleep .1
done
rg -qi 'Confirmed free result' <<<"$rendered"
test "$(cat "$fixture/requests")" = $'cloud\nfree'

# Switching back to Cloud reuses the key saved earlier in the session.
swaymsg "[con_id=$(jq .id <<<"$settings")] focus" >/dev/null
click_window "$settings" 235 198
click_window "$settings" 234 241
swaymsg "[con_id=$(jq .id <<<"$popup")] focus" >/dev/null
for ((i=0; i<20; i++)); do
    rendered="$(screen_text "$popup")"
    if rg -qi 'Confirmed cloud result' <<<"$rendered"; then break; fi
    sleep .1
done
rg -qi 'Confirmed cloud result' <<<"$rendered"
test "$(cat "$fixture/requests")" = $'cloud\nfree\ncloud'

# Edits and panel visibility changes keep the displayed translation until Enter submits the draft.
click_window "$popup" 110 60
wtype ' updated'
sleep .2
rendered="$(screen_text "$popup")"
if ! rg -qi 'Confirmed cloud result' <<<"$rendered"; then
    echo "Editing the source cleared the previous translation" >&2
    exit 1
fi
if rg -qi 'Press Enter' <<<"$rendered"; then
    echo "The result card showed a submission prompt" >&2
    exit 1
fi
click_window "$popup" 140 252
click_window "$popup" 140 252
sleep .2
screen_text "$popup" | rg -qi 'Confirmed cloud result'
test "$(cat "$fixture/requests")" = $'cloud\nfree\ncloud'

click_window "$popup" 110 60
wtype -s 150 -k Return
for ((i=0; i<20; i++)); do
    rendered="$(screen_text "$popup")"
    if rg -qi 'Updated cloud result' <<<"$rendered"; then break; fi
    sleep .1
done
rg -qi 'Updated cloud result' <<<"$rendered"
test "$(cat "$fixture/requests")" = $'cloud\nfree\ncloud\ncloud'

# Bing can be enabled in Settings and translate the submitted text without credentials.
swaymsg "[con_id=$(jq .id <<<"$settings")] focus" >/dev/null
click_window "$settings" 65 141
sleep .2
screen_text "$settings" | rg -qi 'Enable Bing Translator'
click_window "$settings" 596 122
jq -e '.enabled == true' "$fixture/config/altumflow/bing.json" >/dev/null
swaymsg "[con_id=$(jq .id <<<"$popup")] focus" >/dev/null
swaymsg "[con_id=$(jq .id <<<"$popup")] resize set width 520 px height 560 px" >/dev/null
sleep .2
popup="$(await_window "$popup_id")"
for ((i=0; i<20; i++)); do
    rendered="$(screen_text "$popup")"
    if rg -qi 'Bing fixture result' <<<"$rendered"; then break; fi
    sleep .1
done
rg -qi 'Bing Translator' <<<"$rendered"
rg -qi 'Bing fixture result' <<<"$rendered"
test "$(tail -n 1 "$fixture/requests")" = bing

read -r x y < <(jq -r '.rect | "\(.x + .width - 26) \(.y + 18)"' <<<"$popup")
click "$x" "$y"
await_closed "$popup_id"
test -n "$(window "$popup_id.Settings")"
read -r x y < <(jq -r '.rect | "\(.x + .width - 27) \(.y + 18)"' <<<"$settings")
click "$x" "$y"
await_closed "$popup_id.Settings"
