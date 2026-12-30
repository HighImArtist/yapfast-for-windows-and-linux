#!/bin/sh
# Adds Yapfast to your app menu, running from this folder. Run it again after
# moving the folder.
set -e
here=$(cd "$(dirname "$0")" && pwd)
data=${XDG_DATA_HOME:-$HOME/.local/share}
id=io.github.yapfast.Yapfast
install -Dm644 "$here/icon.svg" "$data/icons/hicolor/scalable/apps/$id.svg"
mkdir -p "$data/applications"
exec=$(printf %s "$here/yapfast" | sed 's/[\\&|]/\\&/g')
sed "s|^Exec=yapfast|Exec=\"$exec\"|; s|^Comment=.*|Comment=Chat and voice for Discord|; s|^Keywords=.*|Keywords=Discord;Voice;|" \
    "$here/$id.desktop" > "$data/applications/$id.desktop"
echo "Added Yapfast to your app menu."
