#!/bin/sh
# Starts the app in a simulator and looks whether it stays alive:
# smoke-ios.sh <Ferrix.app>. A picture is in target/smoke afterwards.
set -eu

app=chat.ferrix.Ferrix
out=$PWD/target/smoke
mkdir -p "$out"

# Runs a command, but not for longer than so many seconds: a simulator can
# wait forever. macOS has no `timeout`.
within() {
    echo "$(date +%T) $2 $3 $4" >&2
    perl -e 'alarm shift; exec @ARGV or die "$!\n"' "$@"
}

why() {
    cat "$out/ios-out.log" "$out/ios-err.log" || true
    within 120 xcrun simctl spawn "$phone" log show --last 5m --style compact --predicate 'process == "ferrix"' | tail -n 60 || true
    find ~/Library/Logs/DiagnosticReports -name 'ferrix*' -exec head -c 12000 {} \; || true
}

phone=$(xcrun simctl list devices available | sed -n 's/^ *iPhone.*(\([0-9A-F-]\{36\}\)).*/\1/p' | head -n 1)
within 120 xcrun simctl boot "$phone"
within 600 xcrun simctl bootstatus "$phone"
within 300 xcrun simctl install "$phone" "$1"
if ! within 180 xcrun simctl launch --stdout="$out/ios-out.log" --stderr="$out/ios-err.log" "$phone" "$app"; then
    echo "The app does not start." >&2
    why
    exit 1
fi
sleep 30
within 120 xcrun simctl io "$phone" screenshot "$out/ios.png" || echo "No picture." >&2
within 120 xcrun simctl spawn "$phone" launchctl list >"$out/ios.log"
if ! grep "$app" "$out/ios.log"; then
    echo "The app ended by itself." >&2
    why
    exit 1
fi
echo "The app runs."
