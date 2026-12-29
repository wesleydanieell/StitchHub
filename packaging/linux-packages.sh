#!/usr/bin/env bash
set -euo pipefail

version=${1:?usage: packaging/linux-packages.sh <version>}
root=$(pwd)
nfpm=${NFPM:-nfpm}

mkdir -p build/linux-packages dist
config=build/linux-packages/nfpm.yaml
sed \
    -e "s|@VERSION@|$version|g" \
    -e "s|@ROOT@|$root|g" \
    packaging/nfpm.yaml > "$config"

"$nfpm" pkg --config "$config" --packager deb \
    --target "dist/StitchHub-$version-linux-x86_64.deb"
"$nfpm" pkg --config "$config" --packager rpm \
    --target "dist/StitchHub-$version-linux-x86_64.rpm"
