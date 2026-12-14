#!/usr/bin/env bash
set -euo pipefail

version=$1
appdir=build/StitchHub.AppDir
desktop=data/io.github.stitchhub.StitchHub.desktop
icon=data/icons/hicolor/scalable/apps/io.github.stitchhub.StitchHub.svg
mkdir -p "$appdir/usr/share" dist
loader=$(find /usr/lib -name libpixbufloader-svg.so -print -quit)
query_loaders=$(find /usr/lib -name gdk-pixbuf-query-loaders -print -quit)
test -f "$loader"
test -x "$query_loaders"

tool_dir=$(mktemp -d)
trap 'rm -rf "$tool_dir"' EXIT
download_tool() {
    local repository=$1 tag=$2 name=$3 digest=$4
    curl --fail --silent --show-error --location --retry 3 \
        "https://github.com/$repository/releases/download/$tag/$name" -o "$tool_dir/$name"
    printf '%s  %s\n' "$digest" "$tool_dir/$name" | sha256sum --check
    chmod +x "$tool_dir/$name"
}

download_tool linuxdeploy/linuxdeploy 1-alpha-20251107-1 linuxdeploy-x86_64.AppImage \
    c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d
download_tool AppImage/appimagetool 1.9.1 appimagetool-x86_64.AppImage \
    ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0

"$tool_dir/linuxdeploy-x86_64.AppImage" --appimage-extract-and-run \
    --appdir "$appdir" --executable target/release/stitchhub \
    --library "$loader" --desktop-file "$desktop" --icon-file "$icon" --custom-apprun packaging/AppRun

mkdir -p "$appdir/usr/share/icons" "$appdir/usr/share/glib-2.0/schemas" "$appdir/usr/share/doc/stitchhub"
cp -a /usr/share/icons/{Adwaita,hicolor} "$appdir/usr/share/icons/"
install -Dm644 "$icon" "$appdir/usr/share/icons/hicolor/scalable/apps/${icon##*/}"
"$query_loaders" "$loader" | sed 's|^".*/libpixbufloader-svg\.so"$|"@APPDIR@/usr/lib/libpixbufloader-svg.so"|' > "$appdir/usr/share/svg-loader.cache"
grep -q '"svg"' "$appdir/usr/share/svg-loader.cache"
cp /usr/share/glib-2.0/schemas/gschemas.compiled "$appdir/usr/share/glib-2.0/schemas/"
cp LICENSE licenses/pyembroidery-MIT.txt "$appdir/usr/share/doc/stitchhub/"
for copyright in /usr/share/doc/*/copyright; do
    package=$(basename "$(dirname "$copyright")")
    install -Dm644 "$copyright" "$appdir/usr/share/doc/$package/copyright"
done

ARCH=x86_64 "$tool_dir/appimagetool-x86_64.AppImage" --appimage-extract-and-run \
    "$appdir" "dist/StitchHub-$version-linux-x86_64.AppImage"
