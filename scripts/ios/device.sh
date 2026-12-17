#!/usr/bin/env bash
# Deploy oo to a connected iPhone via xtool. Called by scripts/ios.sh;
# args: <app_dir> <bundle_id>. xtool handles Apple auth + provisioning.
set -euo pipefail

app_dir="$1"
bundle_id="$2"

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