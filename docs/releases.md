# Release packages

StitchHub publishes desktop packages from `.github/workflows/release.yml`.
Pushing a tag matching `v*` builds every package, creates `SHA256SUMS` and
attaches the files to a GitHub Release. Running the workflow manually builds and
uploads the same files as workflow artifacts without publishing a release.

## Formats and targets

| Format | Target | Built on | Notes |
| --- | --- | --- | --- |
| `StitchHub-<version>-linux-x86_64.AppImage` | Linux x86-64 | Ubuntu 24.04 | Portable; needs FUSE or `--appimage-extract-and-run` |
| `StitchHub-<version>-linux-x86_64.deb` | Debian/Ubuntu amd64 | Ubuntu 24.04 | Depends on system GTK4, Libadwaita, SQLite, librsvg, curl and iproute2 |
| `StitchHub-<version>-linux-x86_64.rpm` | Fedora/RHEL-compatible x86_64 | Ubuntu 24.04 | Same runtime dependencies using RPM package names |
| `StitchHub-<version>-linux-x86_64.flatpak` | Linux x86-64 | Flathub `org.gnome.Sdk//50` | Single-file bundle; grants home directory and network access |
| `StitchHub-<version>-windows-x86_64.msi` | Windows x86-64 | MSYS2 UCRT64 | Per-machine install under Program Files with a Start menu shortcut |
| `StitchHub-<version>-windows-x86_64-portable.zip` | Windows x86-64 | MSYS2 UCRT64 | Extracted folder; run `stitchhub.exe` |
| `StitchHub-<version>-macos-arm64.dmg` | Apple Silicon | macOS 15 arm64 runner | Contains `StitchHub.app` and an Applications shortcut |

All packages include the application runtime dependencies (GTK4, Libadwaita,
SQLite and related libraries) except the native Linux `.deb` and `.rpm`, which
use the distribution's system packages. Windows and macOS packages are
self-contained apart from the system `curl` used for Brother network transfers.
The bundled Windows and macOS resources are relocated at startup by
`configure_bundled_resources` in `src/main.rs`.

## Are these formats possible?

Yes. StitchHub is a Rust/GTK4/Libadwaita application and the code now uses
platform-specific data directories, file permissions and network-route
fallbacks so it compiles on Linux, Windows and macOS:

- Linux data: `$XDG_DATA_HOME/stitchhub` or `~/.local/share/stitchhub`.
- Windows data: `%LOCALAPPDATA%\stitchhub`.
- macOS data: `~/Library/Application Support/stitchhub`.

The Linux `.deb`/`.rpm` packages share the Ubuntu 24.04 build and therefore
target glibc 2.39 or newer (for example Ubuntu 24.04+, Debian 13+, Fedora 41+).
The Flatpak avoids that glibc dependency through the GNOME runtime. The AppImage
is also built on Ubuntu 24.04, matching the previous release workflow.

Several practical limitations remain:

- Windows packages are not code-signed, so SmartScreen may warn about an
  unknown publisher.
- macOS packages are ad-hoc signed but not Developer ID signed or notarized, so
  Gatekeeper requires right-click → Open on first launch.
- Windows packages currently target x86-64 only; there is no Windows ARM64 or
  32-bit build.
- The macOS release currently targets Apple Silicon (`arm64`) only. Homebrew no
  longer provides Intel bottles for current macOS runners, so a separate Intel
  build would require another toolchain such as MacPorts or a maintained Intel
  runner.
- Machine discovery on Windows/macOS uses the local IPv4 route and the system
  `curl`, but does not parse platform ARP tables for neighbor prioritization.
- The Brother legacy TLS `@SECLEVEL=1` cipher override is only passed to
  OpenSSL-compatible `curl` on Linux. Windows (Schannel) and macOS curl use
  their native TLS defaults; an OpenSSL-based `curl` on `PATH` may be required
  for older machines.
- Flatpak grants `--filesystem=home` so registered libraries are readable; this
  is broader than a portal-only file workflow.

## Which formats are essential?

A practical minimum release set is:

1. **Linux:** AppImage plus `.deb` and `.rpm`, with Flatpak strongly recommended
   for immutable distributions and Flathub-style distribution.
2. **Windows:** MSI for normal users and the portable zip for users without
   administrator access.
3. **macOS:** a DMG for each supported architecture (currently Apple Silicon
   arm64).

Flatpak is optional for users who already have AppImage or distro packages, but
it is the most robust option for Linux desktop distribution because it avoids
host glibc mismatches. The portable Windows zip is not strictly required if the
MSI is available, but it is useful for testing and locked-down machines.

## Local packaging

Build the release binary first with `cargo build --release --locked` on the
target platform:

```sh
# Linux AppImage
bash packaging/linux.sh 0.1.2

# Linux DEB and RPM (NFPM points to the nfpm binary)
NFPM=/path/to/nfpm bash packaging/linux-packages.sh 0.1.2

# Flatpak
flatpak-builder --user --force-clean --repo=build/flatpak-repo build/flatpak-build \
  packaging/flatpak/io.github.stitchhub.StitchHub.yml
flatpak build-bundle build/flatpak-repo dist/StitchHub-0.1.2-linux-x86_64.flatpak \
  io.github.stitchhub.StitchHub

# Windows (MSYS2 UCRT64 shell)
bash packaging/windows.sh 0.1.2
pwsh packaging/windows/make-msi.ps1 \
  -SourceDir build/windows/StitchHub-0.1.2-windows-x86_64 \
  -Version 0.1.2 \
  -Output dist/StitchHub-0.1.2-windows-x86_64.msi

# macOS
bash packaging/macos.sh 0.1.2
```

The Flatpak manifest uses vendored crate sources in
`packaging/flatpak/cargo-sources.json`. Regenerate that file after changing
`Cargo.lock` with `flatpak-cargo-generator.py Cargo.lock -o
packaging/flatpak/cargo-sources.json` from
[flatpak-builder-tools](https://github.com/flatpak/flatpak-builder-tools/tree/master/cargo).

The macOS bundler requires `rsvg-convert` (from Homebrew `librsvg`), `iconutil`
and `hdiutil`; it copies Homebrew libraries, loaders, schemas, icons and
fontconfig configuration into `StitchHub.app`. The Windows packager requires
`zip`, `ldd`, `gdk-pixbuf-query-loaders` and `glib-compile-schemas` from MSYS2.
