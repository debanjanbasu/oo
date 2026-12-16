#!/usr/bin/env bash
# Build oo for iOS and run it on the simulator (default) or a connected iPhone.
#
#   scripts/ios.sh            simulator: build, bundle, boot, install, launch
#   scripts/ios.sh device     iPhone: build, bundle, ad-hoc sign, xtool install+launch
#
# The iOS backend is pure Rust (objc2) — no Swift involved. xtool re-signs the
# bundle with its own provisioned identifier at install time; simulator runs are
# ad-hoc signed and need only Xcode.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

mode="${1:-sim}"
case "$mode" in
    sim|device) ;;
    *) echo "usage: scripts/ios.sh [sim|device]" >&2; exit 2 ;;
esac

bundle_id="dev.debanjanbasu.oo"
app_name="oo"
app_dir="target/ios/$app_name.app"
target="aarch64-apple-ios-sim"
[[ "$mode" == "device" ]] && target="aarch64-apple-ios"

# Build. IPHONEOS_DEPLOYMENT_TARGET matches the plist's MinimumOSVersion.
IPHONEOS_DEPLOYMENT_TARGET=15.0 cargo build --target "$target"

# Bundle: plain executable + Info.plist, like gpui's own iOS example.
mkdir -p "$app_dir"
cp "target/$target/debug/$app_name" "$app_dir/$app_name"

plist="$(mktemp)"
trap 'rm -f "$plist"' EXIT
cat > "$plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key>
	<string>en</string>
	<key>CFBundleExecutable</key>
	<string>$app_name</string>
	<key>CFBundleIdentifier</key>
	<string>$bundle_id</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>CFBundleName</key>
	<string>$app_name</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleShortVersionString</key>
	<string>0.1.0</string>
	<key>CFBundleVersion</key>
	<string>1</string>
	<key>MinimumOSVersion</key>
	<string>15.0</string>
	<key>UIApplicationSceneManifest</key>
	<dict>
		<key>UIApplicationSupportsMultipleScenes</key>
		<false/>
		<key>UISceneConfigurations</key>
		<dict>
			<key>UIWindowSceneSessionRoleApplication</key>
			<array>
				<dict>
					<key>UISceneConfigurationName</key>
					<string>Default Configuration</string>
					<key>UISceneDelegateClassName</key>
					<string>GPUIIosSceneDelegate</string>
				</dict>
			</array>
		</dict>
	</dict>
	<key>UILaunchScreen</key>
	<dict/>
	<key>UIRequiresFullScreen</key>
	<true/>
	<key>UISupportedInterfaceOrientations</key>
	<array>
		<string>UIInterfaceOrientationPortrait</string>
		<string>UIInterfaceOrientationLandscapeLeft</string>
		<string>UIInterfaceOrientationLandscapeRight</string>
	</array>
</dict>
</plist>
EOF
cp "$plist" "$app_dir/Info.plist"

if [[ "$mode" == "sim" ]]; then
    # Simulator: ad-hoc signature, no provisioning.
    codesign --force --sign - "$app_dir"
else
    # Device: ad-hoc sign the bundle; xtool embeds the provisioning profile
    # and re-signs at install time, so no profile handling here.
    codesign --force --sign - "$app_dir"
fi

echo "Bundled: $app_dir"

if [[ "$mode" == "sim" ]]; then
    # Boot a simulator (reuse a booted one, else create the first available iPhone).
    udid="$(xcrun simctl list devices booted -j | python3 -c '
import json, sys
for runtime in json.load(sys.stdin)["devices"].values():
    for d in runtime:
        if d.get("isBooted"):
            print(d["udid"]); sys.exit()
' || true)"
    if [[ -z "$udid" ]]; then
        read -r udid device_type runtime < <(xcrun simctl list -j devices available | python3 -c '
import json, sys
data = json.load(sys.stdin)
for rid, devices in data["devices"].items():
    if not rid.startswith("com.apple.CoreSimulator.SimRuntime.iOS-"):
        continue
    for d in devices:
        if d.get("isAvailable") and "iPhone" in d.get("deviceTypeIdentifier", ""):
            print(d["udid"], d["deviceTypeIdentifier"], rid); sys.exit()
')
        if [[ -z "$udid" ]]; then
            echo "no available iPhone simulator runtime; install one via Xcode" >&2
            exit 1
        fi
        xcrun simctl create "oo-sim" "$device_type" "$runtime" >/dev/null
        udid="$(xcrun simctl list devices -j | python3 -c '
import json, sys
for runtime in json.load(sys.stdin)["devices"].values():
    for d in runtime:
        if d.get("name") == "oo-sim" and d.get("isAvailable"):
            print(d["udid"]); sys.exit()
')"
    fi
    xcrun simctl boot "$udid" 2>/dev/null || true
    xcrun simctl bootstatus "$udid" -b
    xcrun simctl install "$udid" "$app_dir"
    xcrun simctl launch "$udid" "$bundle_id"
    echo "Running on simulator $udid"
else
    # Pick the first connected device; --udid avoids xtool's interactive picker.
    udid="$(xtool devices --no-wait --usb 2>/dev/null | awk -F']: ' '/\]:/ {print $2; exit}' | tr -d ' ')"
    if [[ -z "$udid" ]]; then
        udid="$(xtool devices --no-wait 2>/dev/null | awk -F']: ' '/\]:/ {print $2; exit}' | tr -d ' ')"
    fi
    if [[ -z "$udid" ]]; then
        echo "no device connected; plug in an iPhone and trust this Mac" >&2
        exit 1
    fi
    xtool install --udid "$udid" "$app_dir"
    # xtool re-signs with its own provisioned identifier (XTL-<team>.<bundle_id>);
    # look it up rather than assuming the original bundle id.
    launch_id="$(xtool ds identifiers list 2>/dev/null | awk -v b="$bundle_id" '
        $1 == "identifier:" && $2 ~ b {print $2; exit}')"
    [[ -z "$launch_id" ]] && launch_id="$bundle_id"
    xtool launch --udid "$udid" "$launch_id"
    echo "Launched on device $udid: $launch_id"
fi
