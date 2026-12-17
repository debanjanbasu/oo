#!/usr/bin/env bash
# Deploy oo to the iOS simulator: boot (reuse or create "oo-sim"), install, launch.
# Called by scripts/ios.sh; args: <app_dir> <bundle_id>. Needs only Xcode.
set -euo pipefail

app_dir="$1"
bundle_id="$2"

# Reuse a booted simulator if one exists.
udid="$(xcrun simctl list devices booted -j |
    jq -r '([.devices[][] | select(.isBooted) | .udid] | .[0]) // empty')"

if [[ -z "$udid" ]]; then
    # Else pick the first available iPhone on an iOS runtime.
    pick="$(xcrun simctl list devices available -j |
        jq -r '([.devices | to_entries[]
            | .key as $k
            | select(.key | startswith("com.apple.CoreSimulator.SimRuntime.iOS-"))
            | .value[]
            | select(.isAvailable and (.deviceTypeIdentifier | contains("iPhone")))
            | "\(.deviceTypeIdentifier) \($k)"] | .[0]) // empty')"
    device_type="${pick%% *}"
    runtime="${pick##* }"
    # Reuse an existing "oo-sim" (simctl create fails on a duplicate name).
    find_oo_sim() {
        xcrun simctl list devices -j |
            jq -r '([.devices[][] | select(.name == "oo-sim" and .isAvailable) | .udid] | .[0]) // empty'
    }
    udid="$(find_oo_sim)"
    if [[ -z "$udid" ]]; then
        xcrun simctl create "oo-sim" "$device_type" "$runtime" >/dev/null
        udid="$(find_oo_sim)"
    fi
fi

xcrun simctl boot "$udid" 2>/dev/null || true
xcrun simctl bootstatus "$udid" -b
xcrun simctl install "$udid" "$app_dir"
xcrun simctl launch "$udid" "$bundle_id"
echo "Running on simulator $udid"