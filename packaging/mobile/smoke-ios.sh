#!/bin/sh
# Starts the app in a simulator and looks whether it stays alive:
# smoke-ios.sh <Ferrix.app>. A picture is in target/smoke afterwards.
set -eu

app=chat.ferrix.Ferrix
out=target/smoke
mkdir -p "$out"
phone=$(xcrun simctl list devices available | sed -n 's/^ *iPhone.*(\([0-9A-F-]\{36\}\)).*/\1/p' | head -n 1)
xcrun simctl boot "$phone"
xcrun simctl bootstatus "$phone"
xcrun simctl install "$phone" "$1"
xcrun simctl launch "$phone" "$app"
sleep 30
xcrun simctl io "$phone" screenshot "$out/ios.png"
xcrun simctl spawn "$phone" launchctl list | tee "$out/ios.log" | grep "$app" || {
    echo "The app ended by itself." >&2
    exit 1
}
echo "The app runs."
