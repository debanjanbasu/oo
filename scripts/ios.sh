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

# App identity comes from Cargo.toml; nothing here duplicates it.
app_name="$(awk -F'"' '/^name = /{print $2; exit}' Cargo.toml)"
version="$(awk -F'"' '/^version = /{print $2; exit}' Cargo.toml)"
bundle_id="dev.debanjanbasu.oo"
# IPHONEOS_DEPLOYMENT_TARGET and the plist's MinimumOSVersion share this.
min_os="15.0"

target="aarch64-apple-ios-sim"
[[ "$mode" == "device" ]] && target="aarch64-apple-ios"

IPHONEOS_DEPLOYMENT_TARGET="$min_os" cargo build --target "$target"

# Bundle: plain executable + Info.plist, like gpui's own iOS example.
app_dir="target/ios/$app_name.app"
mkdir -p "$app_dir"
cp "target/$target/debug/$app_name" "$app_dir/$app_name"
sed -e "s|__APP_NAME__|$app_name|g" \
    -e "s|__BUNDLE_ID__|$bundle_id|g" \
    -e "s|__VERSION__|$version|g" \
    -e "s|__MIN_OS__|$min_os|g" \
    scripts/ios/Info.plist > "$app_dir/Info.plist"

# Both modes ad-hoc sign here; for device, xtool re-signs with its own
# provisioned profile at install time.
codesign --force --sign - "$app_dir"

echo "Bundled: $app_dir"

if [[ "$mode" == "sim" ]]; then
    exec "$repo_root/scripts/ios/sim.sh" "$app_dir" "$bundle_id"
fi
exec "$repo_root/scripts/ios/device.sh" "$app_dir" "$bundle_id"