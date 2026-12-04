# StitchHub

StitchHub is an experimental native Linux embroidery design library and transfer
client, built with Rust, GTK 4, Libadwaita and SQLite. It aims to provide a
Linux-native alternative to Brother Design Database Transfer.

**Early development:** this is not an official Brother product. Network delivery
has been tested on a Brother BP1530L; other models and production workflows
require further verification.

## Features

- Browse local embroidery files and register indexed design libraries with automatic change detection.
- Organize designs and folders with drag-and-drop, clipboard shortcuts and navigation history.
- Preview PES/PEC, DST, JEF, EXP and VP3 stitch geometry, dimensions, stitch counts and color blocks,
  including embedded RGB thread charts where supported.
- Inspect selections, compare model-specific hoop presets and simulate stitch sequences.
- Choose an offline or registered machine as the global planning reference, with model-specific official and custom hoop sizes and configurable duration estimates.
- Discover, register and monitor local Brother machines, including address recovery and storage checks.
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
operations. The addresses and paths below are illustrative; replace them
with your own machine address and local paths before running commands.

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

## Privacy

The application stores machine addresses and identifiers, indexed local
paths and transfer history on the computer where it runs. Queue storage
also contains copies of queued embroidery files. These records are not
sent to GitHub or a telemetry service by StitchHub. Network discovery
contacts local candidate addresses; a transfer sends a design to the
selected machine. The data directory is created with private permissions;
shared permissions and symbolic links at that directory are rejected.
Treat database copies, terminal output, screenshots and
diagnostic logs as potentially sensitive before sharing them.

The documented addresses and test fixtures are synthetic examples.
Actual destination information remains visible where needed for local
operation and troubleshooting.

## Roadmap

- [x] Native library, PES/PEC preview, hoop inspection and simulation
- [x] Persistent queue, batch operations, history and machine monitoring
- [x] Configurable machine-specific embroidery estimates and preflight
- [ ] Validate physical-machine batch delivery, reconnect and address recovery
- [x] Global planning profile and model-specific standard/optional/custom hoop sizes
- [ ] Expand verified network model mappings; improve compatibility guidance
- [x] Decode embedded PES RGB charts (versions 5–10 with supported headers)
- [x] Read standard and extended Tajima DST files
- [x] Read Janome JEF with indexed threads and stop commands
- [x] Read Melco EXP with explicit trim commands
- [x] Read single-design VP3 files with RGB thread blocks
- [ ] Support external EXP thread charts and additional VP3 variants
- [x] Experimental offline PES export with exact internal round-trip validation
- [x] Batch PES export with per-file outcomes and collision protection
- [x] Harden PES/PEC validation of color tables, command limits and motion bounds
- [ ] Validate converted PES on hardware and add transfer integration
- [x] Background monitoring of registered libraries
- [x] Rename designs and copy or move selections without overwriting
- [x] Create folders and safely relocate directory trees
- [x] Folder and design drag-and-drop, clipboard shortcuts and navigation history
- [x] Identity-safe manual address recovery and ambiguous discovery protection
- [x] Monitor all active machines with bounded background polling
- [x] Coalesce selection updates and virtualize inspector summary rows
- [x] Viewport-driven asynchronous thumbnails and bounded texture cache
- [x] Render inspector previews asynchronously and load hoop comparisons on demand
- [x] Coalesce rectangle selection work per frame
- [ ] Further scalability: virtualized cards and lazy catalog metadata (deferred)
- [x] Preserve expanded folder branches across navigation and catalog refreshes
- [x] Expandable preview, clickable hoop comparisons and orientation-aware hoop recommendations
- [x] Destination quick switch and cancellable discovery with actual probe progress
- [x] Native preview, thumbnail, folder, panel and machine status transitions
- [x] Frame-paced simulation, compact inspector and expanded preview/simulation window
- [x] Compact batch summary with individual hoop compatibility indicators
- [ ] Validate reduced-motion behavior across the full interface and profile frame timing
- [ ] Audit transport security, architecture, stability and accessibility
- [ ] Package, automate builds and publish Linux releases

Additional file-management features are deferred until the six priority areas are stable.

PXF remains catalog-only; PXF decoding and conversion are outside the current roadmap.

See [development notes](docs/development.md) for the implementation history,
detailed roadmap, validation records and known limitations.

## License

MIT. See [LICENSE](LICENSE). Third-party palette attribution: [PyEmbroidery MIT notice](licenses/pyembroidery-MIT.txt).
