<p align="center">
  <img src="data/icons/hicolor/scalable/apps/io.github.stitchhub.StitchHub.svg" alt="StitchHub application icon" width="112">
</p>

# StitchHub

[![Linux CI](https://github.com/wesleydanieell/StitchHub/actions/workflows/ci.yml/badge.svg)](https://github.com/wesleydanieell/StitchHub/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
![Platform: Linux](https://img.shields.io/badge/platform-Linux-FCC624?logo=linux&logoColor=black)
![Rust](https://img.shields.io/badge/Rust-2024-000000?logo=rust)
![GTK 4](https://img.shields.io/badge/GTK-4-46a05e?logo=gtk&logoColor=white)
![Status: Development preview](https://img.shields.io/badge/status-development%20preview-orange)

**A native Linux workspace for managing, previewing and transferring machine embroidery designs.**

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

StitchHub is a development preview. Download the Linux x86-64 AppImage from
[GitHub Releases](https://github.com/wesleydanieell/StitchHub/releases/latest),
make it executable, and launch it:

```sh
chmod +x StitchHub-*-linux-x86_64.AppImage
./StitchHub-*-linux-x86_64.AppImage
```

The AppImage is built on Ubuntu 24.04. On systems without FUSE, pass
`--appimage-extract-and-run` to the AppImage. Local machine discovery and
communication use the system's iproute2 and OpenSSL-compatible curl.

To build from source, follow the instructions below.

### Requirements

- Recent stable Rust toolchain with Cargo (Rust 2024 edition).
- GTK 4.10 or newer and Libadwaita 1.5 or newer, with development headers.
- SQLite development headers and `pkg-config`.
- `curl` with OpenSSL-compatible TLS; `iproute2` for local machine discovery.

### Build and run

```sh
git clone https://github.com/wesleydanieell/StitchHub.git
cd StitchHub
cargo build --release --locked
./target/release/stitchhub
```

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
- [x] Build, test and publish Linux AppImage releases.

See the [development notes](docs/development.md) for the detailed implementation
history, validation records and known limitations.

## License

StitchHub is licensed under the [MIT License](LICENSE).
See also the [PyEmbroidery MIT notice](licenses/pyembroidery-MIT.txt) for palette attribution.
