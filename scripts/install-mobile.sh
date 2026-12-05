#!/usr/bin/env bash
# Builds the mobile app and installs it on a device: an id or name from `flutter devices`, or the
# first Android or iOS device when none is given. Android gets a release APK for the device's ABI
# only (the Flutter engine jars of the other ABIs are not cached); the iOS simulator gets a debug
# build, since simulators cannot run release builds.
set -euo pipefail
cd "$(dirname "$0")/../mobile"

read -r id platform emulator < <(flutter devices --machine | python3 -c '
import json, sys
want = sys.argv[1]
devices = [d for d in json.load(sys.stdin) if d["targetPlatform"].startswith(("android", "ios"))]
found = [d for d in devices if not want or want in (d["id"], d["name"])]
if not found:
    sys.exit("No Android or iOS device" + (f" matches {want!r}" if want else " connected") + " (see `flutter devices`)")
d = found[0]
print(d["id"], d["targetPlatform"], str(d["emulator"]).lower())
' "${1:-}")

echo "Installing on $id ($platform)"
case "$platform" in
    android-*)
        flutter build apk --release --target-platform "$platform"
        # adb rather than `flutter install`, which uninstalls first and so loses the saved settings
        adb="${ANDROID_HOME:-$HOME/Library/Android/sdk}/platform-tools/adb"
        "$adb" -s "$id" install -r build/app/outputs/flutter-apk/app-release.apk
        ;;
    ios)
        if [[ "$emulator" == true ]]; then
            flutter build ios --simulator --debug
            xcrun simctl install "$id" build/ios/iphonesimulator/Runner.app
        else
            flutter build ios --release
            flutter install --release -d "$id"
        fi
        ;;
esac
