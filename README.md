# StitchHub

StitchHub is an experimental native Linux embroidery design library and transfer
client, built with Rust, GTK 4, Libadwaita and SQLite. It aims to provide a
Linux-native alternative to Brother Design Database Transfer.

**Early development:** this is not an official Brother product. Network delivery
has been tested on a Brother BP1530L; other models and production workflows
require further verification.

## Features

- Browse local embroidery files and register indexed design libraries with automatic change detection.
- Preview PES/PEC, DST, JEF, EXP and VP3 stitch geometry, dimensions, stitch counts and color blocks,
  including embedded RGB thread charts where supported.
- Inspect selections, compare BP1530L hoop presets and simulate stitch sequences.
- Configure per-machine embroidery duration estimates.
- Register and monitor local Brother machines, including storage checks.
- Prepare, reorder and validate persistent PES transfer queues, with batch
  progress, safe pause between files and explicit uncertain-delivery recovery.
- Search confirmed transfer history.

Other recognized embroidery formats can be cataloged without preview.
Experimental offline PES export is available from the file context menu
and CLI for PEC, DST, JEF, EXP and VP3. Converted files have not yet been
validated on physical machines. The current upload path accepts PES only.

## Build and run

Install a recent stable Rust toolchain, SQLite development headers, GTK 4.10+,
Libadwaita 1.5+, and curl with OpenSSL-compatible TLS. Local discovery also
requires Linux iproute2.

    cargo build --locked
    cargo run --locked
    cargo test --locked
    cargo clippy --all-targets -- -D warnings

The desktop can register a machine by its private IPv4 address. The CLI
provides diagnostics, discovery, inspection, library indexing and queue
operations. For example:

    cargo run -- info 10.42.1.50
    cargo run -- inspect design.pes preview.svg
    cargo run -- convert design.dst converted.pes
    cargo run -- convert-batch /path/to/output design.dst design.jef
    cargo run -- library scan /path/to/designs
    cargo run -- queue list
    cargo run -- queue history

Use your own trusted LAN and machine address. The legacy Brother transport
accepts an untrusted self-signed certificate and uses TLS compatibility
settings for individual requests. It does not cryptographically authenticate
the destination. Do not use on an untrusted network. Uploads require explicit
confirmation in the GUI; uncertain deliveries must be reviewed before retrying.

## Roadmap

- [x] Native library, PES/PEC preview, hoop inspection and simulation
- [x] Persistent queue, batch operations, history and machine monitoring
- [x] Configurable machine-specific embroidery estimates and preflight
- [ ] Validate physical-machine batch delivery, reconnect and address recovery
- [ ] Verify more machine and hoop profiles; improve compatibility guidance
- [x] Decode embedded PES RGB charts (versions 5–10 with supported headers)
- [x] Read standard and extended Tajima DST files
- [x] Read Janome JEF with indexed threads and stop commands
- [x] Read Melco EXP with explicit trim commands
- [x] Read single-design VP3 files with RGB thread blocks
- [ ] Support external EXP thread charts and additional VP3 variants
- [x] Experimental offline PES export with exact internal round-trip validation
- [x] Batch PES export with per-file outcomes and collision protection
- [ ] Validate converted PES on hardware and add transfer integration
- [x] Background monitoring of registered libraries
- [x] Rename designs and copy or move selections without overwriting
- [x] Create folders and safely relocate directory trees
- [ ] Batch rename, clipboard actions, trash, navigation improvements and large-library performance
- [ ] Audit transport security, architecture and accessibility
- [ ] Package and publish Linux releases

PXF remains catalog-only; PXF decoding and conversion are outside the current roadmap.

See [development notes](docs/development.md) for the implementation history,
detailed roadmap, validation records and known limitations.

## License

MIT. See [LICENSE](LICENSE). Third-party palette attribution: [PyEmbroidery MIT notice](licenses/pyembroidery-MIT.txt).
