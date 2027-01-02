#!/bin/sh
# Starts the app in a simulator and looks whether it stays alive:
# smoke-ios.sh <Ferrix.app>. A picture is in target/smoke afterwards.
set -eu

app=chat.ferrix.Ferrix
out=$PWD/target/smoke
mkdir -p "$out"
phone=$(xcrun simctl list devices available | sed -n 's/^ *iPhone.*(\([0-9A-F-]\{36\}\)).*/\1/p' | head -n 1)
xcrun simctl boot "$phone"
xcrun simctl bootstatus "$phone" >"$out/ios-boot.log"
xcrun simctl install "$phone" "$1"
xcrun simctl launch --stdout="$out/ios-out.log" --stderr="$out/ios-err.log" "$phone" "$app"
sleep 30
xcrun simctl io "$phone" screenshot "$out/ios.png"
xcrun simctl spawn "$phone" launchctl list >"$out/ios.log"
if ! grep "$app" "$out/ios.log"; then
    echo "The app ended by itself." >&2
    cat "$out/ios-out.log" "$out/ios-err.log" || true
    xcrun simctl spawn "$phone" log show --last 3m --style compact --predicate 'process == "ferrix"' | tail -n 60 || true
    find ~/Library/Logs/DiagnosticReports -name 'ferrix*' -exec head -c 12000 {} \; || true
    exit 1
fi
echo "The app runs."
