#!/usr/bin/env bash
# Run on macOS after `cargo build --release --locked`.
set -euo pipefail

version=${1:?usage: packaging/macos.sh <version>}
prefix=$(brew --prefix)
app="$PWD/build/StitchHub.app"
resources="$app/Contents/Resources"
native_arch=$(uname -m)
if [[ "$native_arch" == "arm64" ]]; then
    arch_label=arm64
else
    arch_label=x86_64
fi
icon_svg=data/icons/hicolor/scalable/apps/io.github.stitchhub.StitchHub.svg

rm -rf "$app" build/StitchHub.iconset build/dmg
mkdir -p "$app/Contents/MacOS" "$app/Contents/Frameworks" \
    "$resources/share/glib-2.0/schemas" "$resources/share/icons" \
    "$resources/lib/gdk-pixbuf-2.0/2.10.0/loaders" "$resources/etc" \
    "$resources/licenses" dist

cp target/release/stitchhub "$app/Contents/MacOS/stitchhub"
chmod +x "$app/Contents/MacOS/stitchhub"
sed "s/@VERSION@/$version/g" packaging/macos/Info.plist > "$app/Contents/Info.plist"

mkdir -p build/StitchHub.iconset
for size in 16 32 128 256 512; do
    rsvg-convert -w "$size" -h "$size" "$icon_svg" -o "build/StitchHub.iconset/icon_${size}x${size}.png"
    double=$((size * 2))
    rsvg-convert -w "$double" -h "$double" "$icon_svg" \
        -o "build/StitchHub.iconset/icon_${size}x${size}@2x.png"
done
iconutil -c icns build/StitchHub.iconset -o "$resources/StitchHub.icns"

for theme in Adwaita hicolor; do
    if [[ -d "$prefix/share/icons/$theme" ]]; then
        cp -a "$prefix/share/icons/$theme" "$resources/share/icons/"
    fi
done
install -Dm644 "$icon_svg" \
    "$resources/share/icons/hicolor/scalable/apps/io.github.stitchhub.StitchHub.svg"

if [[ -d "$prefix/share/glib-2.0/schemas" ]]; then
    cp -L "$prefix/share/glib-2.0/schemas"/*.xml "$resources/share/glib-2.0/schemas/"
    "$prefix/bin/glib-compile-schemas" "$resources/share/glib-2.0/schemas"
fi

loader_dir="$resources/lib/gdk-pixbuf-2.0/2.10.0/loaders"
if [[ -d "$prefix/lib/gdk-pixbuf-2.0/2.10.0/loaders" ]]; then
    find "$prefix/lib/gdk-pixbuf-2.0/2.10.0/loaders" -maxdepth 1 -type f \
        \( -name '*.so' -o -name '*.dylib' \) -exec cp -L {} "$loader_dir/" \;
    shopt -s nullglob
    loader_files=("$loader_dir"/*)
    shopt -u nullglob
    if ((${#loader_files[@]})); then
        cache="$resources/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache.template"
        "$prefix/bin/gdk-pixbuf-query-loaders" "${loader_files[@]}" > "$cache"
        perl -pi -e "s|\Q$resources\E|@APPDIR@|g; s|\Q$prefix\E|@APPDIR@|g" "$cache"
        grep -q '@APPDIR@' "$cache"
    fi
fi

if [[ -d "$prefix/lib/gio/modules" ]]; then
    mkdir -p "$resources/lib/gio/modules"
    find "$prefix/lib/gio/modules" -maxdepth 1 -type f \
        \( -name '*.so' -o -name '*.dylib' \) -exec cp -L {} "$resources/lib/gio/modules/" \;
fi

if [[ -d "$prefix/etc/fonts" ]]; then
    cp -R "$prefix/etc/fonts" "$resources/etc/fonts"
    find "$resources/etc/fonts" -type f \
        -exec perl -pi -e "s|\Q$prefix\E|@APPDIR@|g" {} +
    if ! grep -q '/System/Library/Fonts' "$resources/etc/fonts/fonts.conf"; then
        perl -0pi -e 's|</fontconfig>|<dir>/System/Library/Fonts</dir><dir>/Library/Fonts</dir></fontconfig>|' \
            "$resources/etc/fonts/fonts.conf"
    fi
fi

cp LICENSE "$resources/licenses/LICENSE"
cp licenses/pyembroidery-MIT.txt "$resources/licenses/pyembroidery-MIT.txt"

python3 packaging/macos/bundle_libs.py "$app" "$prefix"
codesign --force --deep --sign - "$app"

dmg_root=build/dmg
mkdir -p "$dmg_root"
cp -R "$app" "$dmg_root/StitchHub.app"
ln -s /Applications "$dmg_root/Applications"
dmg="dist/StitchHub-$version-macos-$arch_label.dmg"
rm -f "$dmg"
hdiutil create -volname "StitchHub" -srcfolder "$dmg_root" -ov -format UDZO "$dmg"
