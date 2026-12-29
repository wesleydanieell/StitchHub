<p align="center">
  <img src="data/icons/hicolor/scalable/apps/io.github.stitchhub.StitchHub.svg" alt="StitchHub application icon" width="112">
</p>

# StitchHub

[![Linux CI](https://github.com/wesleydanieell/StitchHub/actions/workflows/ci.yml/badge.svg)](https://github.com/wesleydanieell/StitchHub/actions/workflows/ci.yml)
[![Release packages](https://github.com/wesleydanieell/StitchHub/actions/workflows/release.yml/badge.svg)](https://github.com/wesleydanieell/StitchHub/actions/workflows/release.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
![Platform: Linux, Windows, macOS](https://img.shields.io/badge/platform-Linux%20%7C%20Windows%20%7C%20macOS-1f6feb)
![Rust](https://img.shields.io/badge/Rust-2024-000000?logo=rust)
![GTK 4](https://img.shields.io/badge/GTK-4-46a05e?logo=gtk&logoColor=white)
![Status: Development preview](https://img.shields.io/badge/status-development%20preview-orange)

**A native desktop workspace for managing, previewing and transferring machine embroidery designs.**

StitchHub brings design libraries, stitch inspection, hoop planning and a
persistent transfer queue into one desktop application built with Rust, GTK 4,
Libadwaita and SQLite. It is an independent, open-source alternative to the
Brother Design Database Transfer workflow, not an official Brother product.

![StitchHub full-screen library with design thumbnails and hoop compatibility](docs/screenshots/library.png)

## Features

- **Design library:** browse local folders, register indexed libraries, search
  designs and organize files with drag and drop, clipboard shortcuts and
  navigation history.
- **Preview and inspection:** inspect stitch geometry, dimensions, stitch counts,
  color blocks and embedded thread colors in supported formats.
- **Catalog studio:** open a full in-window studio for a registered library,
  the current catalog view or a multi-selection. Export PDF or numbered
  PNG/JPG images in grid, list or one-design-per-page layouts, choose a
  client-facing or internal catalog, set a price per thousand stitches with
  optional rounding, minimum/maximum limits, automatic per-thousand calculation
  from min/max and average price display, edit the catalog title, description
  and card label sizes/colors, configure each displayed value (size, colors,
  stitches, time, price and extension) through collapsible color/size/text
  controls, customize labels and card descriptions with named tokens such as
  `{price}`, `{stitches}` and `{dimensions}` with live preview, select which
  characteristics appear, choose mm or cm
  with optional size rounding, pick card density, use focused sidebar tabs for
  catalog, pricing, visibility, text and appearance settings, apply 12
  coordinated presets, customize page and card backgrounds with solid colors
  or images (including transparent PNGs and SVGs), and manage inclusion with
  preview selection and right-click actions.
- **Hoop planning:** compare hoop compatibility and rotation, choose standard
  or custom sizes, and estimate embroidery time for a selected machine profile.
- **Stitch simulation:** play, pause and step through the stitch sequence, change
  playback speed and navigate color blocks in the sidebar or expanded viewer.
- **Machine management:** discover, register and monitor compatible Brother
  machines on a trusted local network.
- **Transfer queue:** prepare and reorder PES files, validate transfers, track
  confirmed delivery history and explicitly review uncertain deliveries.

## Screenshots

| Stitch simulation | Expanded viewer |
| --- | --- |
| ![Stitch simulation in the inspector](docs/screenshots/simulation.png) | ![Full-screen expanded stitch simulation](docs/screenshots/viewer.png) |

Screenshots show the current desktop interface in Portuguese using synthetic
demonstration designs. No personal libraries or real machine data are shown.

## Format support

| Format | Preview and inspection | Experimental PES export | Network transfer |
| --- | --- | --- | --- |
| PES | Yes | — | Yes, compatible Brother machines |
| PEC | Yes | Yes | — |
| DST | Yes | Yes | — |
| JEF | Yes | Yes | — |
| EXP | Yes, illustrative colors | Yes | — |
| VP3 | Single-design files | Yes | — |
| PXF and other recognized formats | Catalog only | — | — |

PES exports are checked by an internal round trip, but converted files have
not yet been validated on physical machines. The current upload path accepts
PES only; check hoop fit, colors and commands before using any converted file.

## Getting started

StitchHub is a development preview. Download a package for your desktop from
[GitHub Releases](https://github.com/wesleydanieell/StitchHub/releases/latest):

| Platform | Packages |
| --- | --- |
| Linux x86-64 | AppImage, `.deb`, `.rpm`, Flatpak bundle |
| Windows x86-64 | `.msi` installer, portable `.zip` |
| macOS | `.dmg` for Apple Silicon (`arm64`) and Intel (`x86_64`) |

Linux releases are built on Ubuntu 24.04. The AppImage needs no installation;
on systems without FUSE, pass `--appimage-extract-and-run` to the AppImage. The
`.deb` and `.rpm` packages register the desktop launcher and icon, while the
Flatpak bundle can be installed with `flatpak install --user` and run from the
application launcher. Flatpak access to the local network and home directory is
required for registered design libraries and Brother machine transfers.

Windows packages include the GTK/Libadwaita runtime and must be run on 64-bit
Windows 10 or newer. The MSI installs StitchHub under Program Files and adds a
Start menu shortcut; the portable zip can be extracted anywhere and started by
running `stitchhub.exe`. The packages are currently unsigned, so SmartScreen may
show an unknown-publisher warning.

macOS packages contain the GTK/Libadwaita runtime and the application bundle.
Open the DMG and drag StitchHub to Applications. The current builds are ad-hoc
signed but not notarized, so Gatekeeper may require right-clicking the app and
choosing Open the first time.

Local machine discovery and communication use the system's `curl` and network
tools. On Linux, OpenSSL-compatible `curl` and `iproute2` are used for the
legacy Brother TLS compatibility settings and neighbor prioritization. Windows
and macOS use their system `curl`; if a machine only accepts the legacy OpenSSL
security level, install an OpenSSL-based `curl` on `PATH`. On Windows and macOS
subnet discovery and reconnect fall back to the local IPv4 route without
neighbor-list prioritization.

To build from source, follow the instructions below.

### Requirements

- Recent stable Rust toolchain with Cargo (Rust 2024 edition).
- GTK 4.10 or newer and Libadwaita 1.5 or newer, with development headers.
- SQLite development headers and `pkg-config`.
- Linux: `curl` with OpenSSL-compatible TLS; `iproute2` for local machine discovery.
- Windows/macOS: system `curl` for machine transfers.

### Build and run

```sh
git clone https://github.com/wesleydanieell/StitchHub.git
cd StitchHub
cargo build --release --locked
./target/release/stitchhub
```

On Windows, build from an MSYS2 **UCRT64** shell with
`mingw-w64-ucrt-x86_64-rust`, `gtk4`, `libadwaita`, `sqlite3`, `librsvg`,
`gdk-pixbuf2`, `adwaita-icon-theme`, `hicolor-icon-theme`, `fontconfig`,
`gsettings-desktop-schemas` and `pkgconf` installed. On macOS, install the
Homebrew packages `gtk4`, `libadwaita`, `sqlite`, `librsvg`,
`adwaita-icon-theme`, `hicolor-icon-theme` and `pkgconf`.

### Release packages

The [release workflow](.github/workflows/release.yml) builds all desktop
packages on version tags (`v*`) and can also be run manually. A manual run
uploads the packages as workflow artifacts without publishing a GitHub Release;
a `v*` tag publishes the GitHub Release and `SHA256SUMS`. Individual packaging
scripts live in `packaging/`:

```sh
# Linux x86-64 (build first with cargo build --release --locked)
bash packaging/linux.sh "$(cargo pkgid --locked | sed 's/.*[@#]//')"
NFPM=/path/to/nfpm bash packaging/linux-packages.sh 0.1.2
flatpak-builder --user --force-clean --repo=build/repo build/flatpak \
  packaging/flatpak/io.github.stitchhub.StitchHub.yml

# Windows UCRT64 shell (build first with cargo build --release --locked)
bash packaging/windows.sh 0.1.2
pwsh packaging/windows/make-msi.ps1 -SourceDir build/windows/StitchHub-0.1.2-windows-x86_64 \
  -Version 0.1.2 -Output dist/StitchHub-0.1.2-windows-x86_64.msi

# macOS (build first with cargo build --release --locked)
bash packaging/macos.sh 0.1.2
```

See [docs/releases.md](docs/releases.md) for package contents, architecture
notes and current signing limitations.

### Desktop integration (optional)

After building the release executable, install the binary, launcher and icon
for your user:

```sh
install -Dm755 target/release/stitchhub ~/.local/bin/stitchhub
install -Dm644 data/io.github.stitchhub.StitchHub.desktop \
  ~/.local/share/applications/io.github.stitchhub.StitchHub.desktop
install -Dm644 data/icons/hicolor/scalable/apps/io.github.stitchhub.StitchHub.svg \
  ~/.local/share/icons/hicolor/scalable/apps/io.github.stitchhub.StitchHub.svg
```

Ensure `~/.local/bin` is on your desktop session's PATH. StitchHub should
then appear in the application launcher with its icon. If an existing icon
cache prevents the new icon from appearing, refresh it with
`gtk4-update-icon-cache -f -t ~/.local/share/icons/hicolor` (if available).

### Command-line tools

The same executable supports offline inspection and conversion, library
indexing and queue administration.

```sh
stitchhub inspect design.pes preview.svg
stitchhub convert design.dst converted.pes
stitchhub convert-batch /path/to/output design.dst design.jef
stitchhub library scan /path/to/designs
stitchhub queue list
stitchhub queue history
```

Use `./target/release/stitchhub` instead of `stitchhub` if it is not on your PATH.

## Machine compatibility and safety

Network delivery has been tested on a Brother BP1530L. Other models, batch
delivery, reconnect behavior and converted designs require further hardware
verification.

The legacy Brother transport accepts an untrusted self-signed certificate and
uses TLS compatibility settings for individual requests. It does not
cryptographically authenticate the destination. Use only a trusted local
network; never expose machine services to the internet. GUI uploads require
explicit confirmation, and uncertain deliveries must be reviewed before retrying.
The OpenSSL `@SECLEVEL=1` cipher override is applied on Linux; Windows and macOS
use the system curl TLS backend and may need an OpenSSL-based curl for older
machines.

Local machine addresses and identifiers, indexed paths, transfer history and
queued design copies are stored in a private application data directory.
StitchHub does not send these records to GitHub or a telemetry service.
Treat database copies, logs and screenshots as potentially sensitive before sharing.

## Development

```sh
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

### Roadmap

- [ ] Validate large-library performance and malformed-file handling.
- [ ] Verify physical-machine batch delivery, reconnect and address recovery.
- [ ] Expand verified model compatibility and validate converted PES on hardware.
- [ ] Improve accessibility, reduced-motion behavior and interaction reliability.
- [x] Build, test and publish Linux, Windows and macOS release packages.
- [ ] Code-sign Windows installers and notarize macOS builds with published certificates.

See the [development notes](docs/development.md) for the detailed implementation
history, validation records and known limitations.

## License

StitchHub is licensed under the [MIT License](LICENSE).
See also the [PyEmbroidery MIT notice](licenses/pyembroidery-MIT.txt) for palette attribution.
