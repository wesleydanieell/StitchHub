#!/usr/bin/env bash
# Run from an MSYS2 UCRT64 shell after `cargo build --release --locked`.
set -euo pipefail

version=${1:?usage: packaging/windows.sh <version>}
prefix=${MSYSTEM_PREFIX:-/ucrt64}
stage="build/windows/StitchHub-$version-windows-x86_64"
archive="$PWD/dist/StitchHub-$version-windows-x86_64-portable.zip"
loader_rel="lib/gdk-pixbuf-2.0/2.10.0/loaders"
loader_dir="$stage/$loader_rel"

rm -rf "$stage"
mkdir -p "$stage" "$loader_dir" dist
cp target/release/stitchhub.exe "$stage/stitchhub.exe"

declare -a pending=("$PWD/target/release/stitchhub.exe")
declare -A seen=()

if [[ -d "$prefix/lib/gdk-pixbuf-2.0/2.10.0/loaders" ]]; then
    for file in "$prefix/lib/gdk-pixbuf-2.0/2.10.0/loaders"/*; do
        [[ -f "$file" ]] || continue
        cp -L "$file" "$loader_dir/${file##*/}"
        pending+=("$file")
    done
fi
if [[ -d "$prefix/lib/gio/modules" ]]; then
    mkdir -p "$stage/lib/gio/modules"
    for file in "$prefix/lib/gio/modules"/*; do
        [[ -f "$file" ]] || continue
        cp -L "$file" "$stage/lib/gio/modules/${file##*/}"
        pending+=("$file")
    done
fi

# Copy the complete runtime DLL closure from MSYS2 next to the executable.
while ((${#pending[@]})); do
    current=${pending[0]}
    pending=("${pending[@]:1}")
    while IFS= read -r dependency; do
        [[ -n "$dependency" ]] || continue
        base=${dependency##*/}
        if [[ -z "${seen[$base]:-}" ]]; then
            seen[$base]=1
            cp -L "$dependency" "$stage/$base"
            pending+=("$dependency")
        fi
    done < <(ldd "$current" 2>/dev/null | awk -v prefix="$prefix/" '{
        for (i = 1; i <= NF; i++) {
            if (index($i, prefix) == 1) print $i
        }
    }' | sort -u)
done

if [[ -d "$prefix/share/glib-2.0/schemas" ]]; then
    mkdir -p "$stage/share/glib-2.0/schemas"
    find "$prefix/share/glib-2.0/schemas" -maxdepth 1 -type f -name '*.xml' \
        -exec cp -L {} "$stage/share/glib-2.0/schemas/" \;
    "$prefix/bin/glib-compile-schemas" "$stage/share/glib-2.0/schemas"
fi

if [[ -d "$prefix/share/icons" ]]; then
    mkdir -p "$stage/share/icons"
    for theme in Adwaita hicolor; do
        if [[ -d "$prefix/share/icons/$theme" ]]; then
            cp -a "$prefix/share/icons/$theme" "$stage/share/icons/"
        fi
    done
fi
install -Dm644 data/icons/hicolor/scalable/apps/io.github.stitchhub.StitchHub.svg \
    "$stage/share/icons/hicolor/scalable/apps/io.github.stitchhub.StitchHub.svg"

if [[ -d "$prefix/etc/fonts" ]]; then
    mkdir -p "$stage/etc"
    cp -a "$prefix/etc/fonts" "$stage/etc/fonts"
    prefix_win=$(cygpath -m "$prefix")
    find "$stage/etc/fonts" -type f -exec sed -i \
        -e "s|$prefix_win|@APPDIR@|g" \
        -e "s|$prefix|@APPDIR@|g" {} +
    if ! grep -q 'Windows/Fonts' "$stage/etc/fonts/fonts.conf"; then
        perl -0pi -e 's|</fontconfig>|<dir>C:/Windows/Fonts</dir></fontconfig>|' \
            "$stage/etc/fonts/fonts.conf"
    fi
fi

query_loaders="$prefix/bin/gdk-pixbuf-query-loaders"
if [[ -x "$query_loaders" ]]; then
    shopt -s nullglob
    loader_files=("$loader_dir"/*)
    shopt -u nullglob
    if ((${#loader_files[@]})); then
        cache="$stage/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache.template"
        (
            cd "$stage"
            "$query_loaders" "$loader_rel"/*
        ) > "$cache"
        stage_win=$(cygpath -m "$stage")
        prefix_win=$(cygpath -m "$prefix")
        sed -i \
            -e "s|$stage_win/|@APPDIR@/|g" \
            -e "s|$prefix_win/|@APPDIR@/|g" \
            -e 's#"(@APPDIR@/)?lib/gdk-pixbuf-2\.0/#"@APPDIR@/lib/gdk-pixbuf-2.0/#g' \
            "$cache"
        grep -q '@APPDIR@' "$cache"
    fi
fi

mkdir -p "$stage/licenses"
cp LICENSE "$stage/LICENSE"
cp licenses/pyembroidery-MIT.txt "$stage/licenses/pyembroidery-MIT.txt"

rm -f "$archive"
(cd "$stage" && zip -qr "$archive" .)
