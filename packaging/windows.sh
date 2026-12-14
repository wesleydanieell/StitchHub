#!/usr/bin/env bash
set -euo pipefail

version=$1
package="build/StitchHub-$version-windows-x86_64"
icon=data/icons/hicolor/scalable/apps/io.github.stitchhub.StitchHub.svg
mkdir -p "$package/bin" "$package/share/icons" "$package/share/glib-2.0/schemas" dist
cp target/release/stitchhub.exe "$MINGW_PREFIX/bin/curl.exe" "$package/bin/"
cp -a "$MINGW_PREFIX/share/icons/"{Adwaita,hicolor} "$package/share/icons/"
cp "$MINGW_PREFIX/share/glib-2.0/schemas/gschemas.compiled" "$package/share/glib-2.0/schemas/"
install -Dm644 "$icon" "$package/share/icons/hicolor/scalable/apps/${icon##*/}"
cp -a "$MINGW_PREFIX/share/licenses" "$package/share/"
cp LICENSE licenses/pyembroidery-MIT.txt "$package/"
printf 'Open bin\\stitchhub.exe to start StitchHub. Keep the extracted folder intact.\r\n' > "$package/Start here.txt"

# Copy the recursive PE imports available in the MSYS2 prefix. The Windows
# system DLLs remain supplied by Windows.
pending=("$package/bin/stitchhub.exe" "$package/bin/curl.exe")
while (("${#pending[@]}")); do
    binary=${pending[0]}
    pending=("${pending[@]:1}")
    imports=$(objdump -p "$binary" | awk '/DLL Name:/ { print $3 }')
    while IFS= read -r dll; do
        if [[ -n "$dll" && -f "$MINGW_PREFIX/bin/$dll" && ! -f "$package/bin/$dll" ]]; then
            cp "$MINGW_PREFIX/bin/$dll" "$package/bin/"
            pending+=("$package/bin/$dll")
        fi
    done <<< "$imports"
done

(
    cd build
    zip -qr "../dist/${package##*/}.zip" "${package##*/}"
)
