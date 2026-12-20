#!/usr/bin/env bash
set -euo pipefail

unset HOMEBREW_ASK
export IPHONEOS_DEPLOYMENT_TARGET="16.0"

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

npm run build

if [ ! -f "src-tauri/gen/apple/project.yml" ]; then
  npm run tauri -- ios init --ci --skip-targets-install
fi

if [ -d "$ROOT_DIR/src-tauri/icons/ios" ] && [ -d "$ROOT_DIR/src-tauri/gen/apple/Assets.xcassets/AppIcon.appiconset" ]; then
  cp -f "$ROOT_DIR/src-tauri/icons/ios/"*.png "$ROOT_DIR/src-tauri/gen/apple/Assets.xcassets/AppIcon.appiconset/"
fi

cargo build --manifest-path src-tauri/Cargo.toml --target aarch64-apple-ios --release --lib --features tauri/custom-protocol

LIB_SRC="$ROOT_DIR/src-tauri/target/aarch64-apple-ios/release/libmulti_agent_account_manager_lib.a"
LIB_DST_DIR="$ROOT_DIR/src-tauri/gen/apple/Externals/arm64/release"
if [ ! -f "$LIB_SRC" ]; then
  echo "未找到编译后的 iOS 静态库: $LIB_SRC" >&2
  exit 1
fi
mkdir -p "$LIB_DST_DIR"
cp -f "$LIB_SRC" "$LIB_DST_DIR/libapp.a"

python3 - "$ROOT_DIR/src-tauri/gen/apple/project.yml" "$ROOT_DIR/src-tauri/tauri.conf.json" <<'PY'
import json
import pathlib
import re
import sys

path = pathlib.Path(sys.argv[1])
app_version = json.loads(pathlib.Path(sys.argv[2]).read_text(encoding="utf-8"))["version"]
text = path.read_text(encoding="utf-8")
orig = text

text = re.sub(
    r"(?m)^(\s*CFBundleShortVersionString:\s*).*$",
    rf'\1"{app_version}"',
    text,
)
text = re.sub(
    r"(?m)^(\s*CFBundleVersion:\s*).*$",
    rf'\1"{app_version}"',
    text,
)

if "- sdk: Network.framework" not in text:
    anchor = "      - sdk: WebKit.framework\n"
    if anchor in text:
        text = text.replace(anchor, anchor + "      - sdk: Network.framework\n", 1)
if "- sdk: AVFoundation.framework" not in text:
    anchor = "      - sdk: Network.framework\n"
    if anchor in text:
        text = text.replace(anchor, anchor + "      - sdk: AVFoundation.framework\n", 1)
for sdk_dep in ("CoreFoundation.framework", "SystemConfiguration.framework", "libresolv.tbd"):
    dep_line = f"- sdk: {sdk_dep}"
    if dep_line not in text:
        anchor = "      - sdk: AVFoundation.framework\n"
        if anchor in text:
            text = text.replace(anchor, f"{anchor}      {dep_line}\n", 1)

text = text.replace("      PRODUCT_NAME: 叠号\n", "      PRODUCT_NAME: AccountManager\n")
# Ensure the account-session Swift package is linked: its @_cdecl
# init_plugin_account_session is only referenced from Rust, and newer
# Xcode/tauri-cli combos can generate project.yml without the plugin
# package, failing at link time with an undefined symbol.
# The tauri-cli project.yml template has NO top-level "packages:" section,
# so the package definition must be created, not just the dependency --
# a bare "- package:" reference fails xcodegen spec validation.
pkg_def = "  tauri-plugin-account-session:\n    path: ../../plugins/account-session/ios\n"
if not re.search(r"(?m)^  tauri-plugin-account-session:", text):
    if re.search(r"(?m)^packages:\s*$", text):
        text = re.sub(r"(?m)^(packages:\s*\n)", r"\1" + pkg_def, text, count=1)
    elif re.search(r"(?m)^targets:", text):
        text = re.sub(
            r"(?m)^(targets:)",
            "packages:\n" + pkg_def + "\n" + r"\1",
            text,
            count=1,
        )
if "- package: tauri-plugin-account-session" not in text:
    anchor_dep = "      - sdk: WebKit.framework\n"
    if anchor_dep in text:
        text = text.replace(
            anchor_dep,
            "      - package: tauri-plugin-account-session\n" + anchor_dep,
            1,
        )

if "        CFBundleDisplayName:" not in text:
    text = text.replace(
        "        LSRequiresIPhoneOS: true\n",
        "        CFBundleDisplayName: 叠号\n        LSRequiresIPhoneOS: true\n",
        1,
    )
for key in ("LSSupportsOpeningDocumentsInPlace", "UIFileSharingEnabled"):
    if f"        {key}:" not in text:
        anchor = "        LSRequiresIPhoneOS: true\n"
        text = text.replace(anchor, f"{anchor}        {key}: true\n", 1)
if "        NSLocalNetworkUsageDescription:" not in text:
    text = text.replace(
        "        LSRequiresIPhoneOS: true\n",
        "        LSRequiresIPhoneOS: true\n        NSLocalNetworkUsageDescription: 用于局域网多端加密同步账号与登录态\n",
        1,
    )
if "        NSCameraUsageDescription:" not in text:
    text = text.replace(
        "        NSLocalNetworkUsageDescription: 用于局域网多端加密同步账号与登录态\n",
        "        NSLocalNetworkUsageDescription: 用于局域网多端加密同步账号与登录态\n        NSCameraUsageDescription: 用于扫描局域网同步二维码，快速导入账号与登录态\n",
        1,
    )
if "        NSMicrophoneUsageDescription:" not in text:
    text = text.replace(
        "        NSCameraUsageDescription: 用于扫描局域网同步二维码，快速导入账号与登录态\n",
        "        NSCameraUsageDescription: 用于扫描局域网同步二维码，快速导入账号与登录态\n        NSMicrophoneUsageDescription: 用于在 AI 助手页面中进行实时语音对话\n",
        1,
    )
if "        NSAppTransportSecurity:" not in text:
    text = text.replace(
        "        LSRequiresIPhoneOS: true\n",
        "        LSRequiresIPhoneOS: true\n        NSAppTransportSecurity:\n          NSAllowsLocalNetworking: true\n",
        1,
    )

text = text.replace("      - path: LaunchScreen.storyboard\n", "")
text = text.replace("        UILaunchStoryboardName: LaunchScreen\n", "        UILaunchScreen: {}\n")

old_script = '          npm run -- tauri ios xcode-script'
new_script = '          [ "${SKIP_TAURI_XCODE_SCRIPT:-0}" = "1" ] || npm run -- tauri ios xcode-script'
if new_script not in text and old_script in text:
    text = text.replace(old_script, new_script, 1)

icons_block = (
    "        CFBundleIcons:\n"
    "          CFBundlePrimaryIcon:\n"
    "            CFBundleIconFiles:\n"
    "              - AppIcon60x60\n"
    "        CFBundleIcons~ipad:\n"
    "          CFBundlePrimaryIcon:\n"
    "            CFBundleIconFiles:\n"
    "              - AppIcon60x60\n"
    "              - AppIcon76x76\n"
    "              - AppIcon83.5x83.5\n"
)

text = text.replace("      - path: Assets.xcassets\n", "")
if "CFBundleIcons:" not in text:
    launch_anchor = "        UILaunchScreen: {}\n"
    if launch_anchor in text:
        text = text.replace(launch_anchor, launch_anchor + icons_block, 1)

if text != orig:
    path.write_text(text, encoding="utf-8")
PY

(
  cd "$ROOT_DIR/src-tauri/gen/apple"
  xcodegen generate --spec project.yml
)

OUT_DIR="$ROOT_DIR/src-tauri/target/ios"
BUILD_DIR="$OUT_DIR/Build"
SYM_DIR="$OUT_DIR/Sym"
OBJ_DIR="$OUT_DIR/Obj"
PAYLOAD_DIR="$OUT_DIR/Payload"
IPA_PATH="$OUT_DIR/account-manager-ios-unsigned.ipa"

rm -rf "$BUILD_DIR" "$PAYLOAD_DIR" "$IPA_PATH"
mkdir -p "$BUILD_DIR" "$SYM_DIR" "$OBJ_DIR"

SKIP_TAURI_XCODE_SCRIPT=1 xcodebuild \
  -project "$ROOT_DIR/src-tauri/gen/apple/multi-agent-account-manager.xcodeproj" \
  -target "multi-agent-account-manager_iOS" \
  -configuration release \
  -sdk iphoneos \
  CONFIGURATION_BUILD_DIR="$BUILD_DIR" \
  SYMROOT="$SYM_DIR" \
  OBJROOT="$OBJ_DIR" \
  ARCHS=arm64 \
  ONLY_ACTIVE_ARCH=YES \
  CODE_SIGNING_ALLOWED=NO \
  CODE_SIGNING_REQUIRED=NO \
  CODE_SIGN_IDENTITY="" \
  DEVELOPMENT_TEAM="" \
  IPHONEOS_DEPLOYMENT_TARGET=16.0 \
  build

APP_PATH="$(find "$BUILD_DIR" -maxdepth 1 -name '*.app' -print -quit)"
if [ -z "$APP_PATH" ] || [ ! -d "$APP_PATH" ]; then
  echo "未找到构建产物 .app" >&2
  exit 1
fi

ICON_SRC_DIR="$ROOT_DIR/src-tauri/gen/apple/Assets.xcassets/AppIcon.appiconset"
cp -f "$ICON_SRC_DIR/AppIcon-60x60@2x.png" "$APP_PATH/AppIcon60x60@2x.png"
cp -f "$ICON_SRC_DIR/AppIcon-60x60@3x.png" "$APP_PATH/AppIcon60x60@3x.png"
cp -f "$ICON_SRC_DIR/AppIcon-76x76@2x.png" "$APP_PATH/AppIcon76x76@2x~ipad.png"
cp -f "$ICON_SRC_DIR/AppIcon-83.5x83.5@2x.png" "$APP_PATH/AppIcon83.5x83.5@2x~ipad.png"

# The project.yml CFBundleIcons injection above is anchored on the
# UILaunchScreen line and silently no-ops when the generated template
# differs, leaving the built Info.plist without CFBundleIcons. Inject
# directly into the built plist instead -- guaranteed regardless of
# template shape. Idempotent: delete first, then add.
PLIST_BUDDY=/usr/libexec/PlistBuddy
"$PLIST_BUDDY" -c "Delete :CFBundleIcons" "$APP_PATH/Info.plist" 2>/dev/null || true
"$PLIST_BUDDY" -c "Delete :CFBundleIcons~ipad" "$APP_PATH/Info.plist" 2>/dev/null || true
"$PLIST_BUDDY" -c "Add :CFBundleIcons dict" "$APP_PATH/Info.plist"
"$PLIST_BUDDY" -c "Add :CFBundleIcons:CFBundlePrimaryIcon dict" "$APP_PATH/Info.plist"
"$PLIST_BUDDY" -c "Add :CFBundleIcons:CFBundlePrimaryIcon:CFBundleIconFiles array" "$APP_PATH/Info.plist"
"$PLIST_BUDDY" -c "Add :CFBundleIcons:CFBundlePrimaryIcon:CFBundleIconFiles:0 string AppIcon60x60" "$APP_PATH/Info.plist"
"$PLIST_BUDDY" -c "Add :CFBundleIcons~ipad dict" "$APP_PATH/Info.plist"
"$PLIST_BUDDY" -c "Add :CFBundleIcons~ipad:CFBundlePrimaryIcon dict" "$APP_PATH/Info.plist"
"$PLIST_BUDDY" -c "Add :CFBundleIcons~ipad:CFBundlePrimaryIcon:CFBundleIconFiles array" "$APP_PATH/Info.plist"
"$PLIST_BUDDY" -c "Add :CFBundleIcons~ipad:CFBundlePrimaryIcon:CFBundleIconFiles:0 string AppIcon60x60" "$APP_PATH/Info.plist"
"$PLIST_BUDDY" -c "Add :CFBundleIcons~ipad:CFBundlePrimaryIcon:CFBundleIconFiles:1 string AppIcon76x76" "$APP_PATH/Info.plist"
"$PLIST_BUDDY" -c "Add :CFBundleIcons~ipad:CFBundlePrimaryIcon:CFBundleIconFiles:2 string AppIcon83.5x83.5" "$APP_PATH/Info.plist"

if [ ! -f "$APP_PATH/Assets.car" ] && [ ! -f "$APP_PATH/AppIcon60x60@2x.png" ]; then
  echo "构建产物缺少 AppIcon（未生成 Assets.car 且无兜底 PNG）" >&2
  exit 1
fi
# Do NOT use `plutil -p | grep -q` here: grep -q exits on first match,
# plutil then dies with SIGPIPE, and `set -o pipefail` turns the whole
# pipeline into a failure even though CFBundleIcons is present -- which
# is exactly how the previous build failed after a successful injection.
# Ask PlistBuddy for the key directly instead (no pipe, no SIGPIPE).
if ! "$PLIST_BUDDY" -c "Print :CFBundleIcons" "$APP_PATH/Info.plist" >/dev/null 2>&1; then
  echo "构建产物 Info.plist 缺少 CFBundleIcons" >&2
  plutil -p "$APP_PATH/Info.plist" >&2 || true
  exit 1
fi
echo "CFBundleIcons present in $APP_PATH/Info.plist:"
"$PLIST_BUDDY" -c "Print :CFBundleIcons" "$APP_PATH/Info.plist"

mkdir -p "$PAYLOAD_DIR"
cp -R "$APP_PATH" "$PAYLOAD_DIR/"
APP_BASENAME="$(basename "$APP_PATH")"
rm -rf "$PAYLOAD_DIR/$APP_BASENAME/_CodeSignature"

(
  cd "$OUT_DIR"
  zip -qry "account-manager-ios-unsigned.ipa" "Payload"
)
rm -rf "$PAYLOAD_DIR"

echo "Generated unsigned IPA: $IPA_PATH"
ls -lh "$IPA_PATH"
