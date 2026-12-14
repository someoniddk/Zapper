#!/bin/sh
# Adds Zapper to the application menu for this user, which also gives its
# window the Zapper icon (Wayland desktops look the icon up there).
# Undo: delete the two files it names.
set -e
root=$(cd "$(dirname "$0")/../.." && pwd)
app="$root/target/release/zapper"
[ -x "$app" ] || { echo "Build Zapper first: cargo build --release" >&2; exit 1; }
data="${XDG_DATA_HOME:-$HOME/.local/share}"
icon="$data/icons/hicolor/256x256/apps/zapper.png"
entry="$data/applications/zapper.desktop"
mkdir -p "$(dirname "$icon")" "$(dirname "$entry")"
cp "$root/assets/brand/zapper-icon.png" "$icon"
cat > "$entry" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Zapper
Comment=Flash-free GoAnimate video maker
Exec="$app"
Icon=zapper
Terminal=false
Categories=AudioVideo;Video;
DESKTOP
echo "Installed $entry"
echo "Installed $icon"
