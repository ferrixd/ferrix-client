#!/bin/sh
# Installs the app on a running Android and looks whether it stays alive:
# smoke.sh <apk>. A picture and the log are in target/smoke afterwards.
set -eu

app=chat.ferrix.app
out=target/smoke
mkdir -p "$out"
adb install -r "$1"
adb logcat -c
adb shell am start -W -n "$app/.FerrixActivity"

# An interface that does not load ends the app long before.
sleep "${FERRIX_SMOKE_SECONDS:-20}"
adb exec-out screencap -p > "$out/android.png"
adb logcat -d > "$out/android.log"
if grep -E "FATAL EXCEPTION|Fatal signal|ferrix-app/ui/.*(Error|is not)|panicked at" "$out/android.log"; then
    echo "Something went wrong." >&2
    exit 1
fi
adb shell pidof "$app" || {
    echo "The app ended by itself." >&2
    grep -i -E "ferrix|AndroidRuntime|qt" "$out/android.log" | tail -n 50 >&2
    exit 1
}
# The bar of Ferrix is only there once the interface is.
echo "The app runs."
