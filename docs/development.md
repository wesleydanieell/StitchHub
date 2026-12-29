# StitchHub development notes

Historical implementation notes. Some earlier limitations have since been addressed; see the current README and roadmap below.

Experimental Linux embroidery library and transfer client. Phase 1 implements
Brother WLAN diagnostics, local network discovery, persistent sequential
PES transfers and a local PES/PEC catalog in Rust; no deletion or sewing control.

## Run

Requires Rust, SQLite 3 development headers, GTK 4.10+, Libadwaita 1.5+
and curl with OpenSSL-compatible TLS.

Launch the graphical application with:

    cargo run

Optionally prefill a known machine address with STITCHHUB_MACHINE.
All example addresses below are synthetic private IPv4 addresses; substitute
your own machine address or subnet before running commands.
The command-line interface remains available:

    cargo run -- info 10.42.1.50
    cargo run -- status 10.42.1.50
    cargo run -- send 10.42.1.50 design.pes
    cargo run -- discover 10.42.1.0/24
    cargo run -- queue add 10.42.1.50 design.pes
    cargo run -- queue list
    cargo run -- queue run
    cargo run -- inspect design.pes preview.svg
    cargo run -- library scan /path/to/designs
    cargo run -- library list
    cargo run -- library search floral
    cargo test

Replace the example IP with the machine's actual address. Connect only to a
trusted local network. The machine uses an untrusted self-signed certificate;
the current diagnostic transport does not authenticate its identity cryptographically.
The diagnostic connection explicitly uses TLS 1.2 and OpenSSL security
level 1 for compatibility. No system TLS settings are changed. Do not use over an untrusted network.

## Unstable Wi-Fi

Read-only diagnostics attempt each request at most three times on transient
transport failures, with 1s and 2s backoff. Permanent HTTP/TLS errors and invalid
responses fail without retrying. Each attempt has a 15s connection timeout and
30s total timeout. Uploads must never inherit this automatic retry policy:
a lost reply may mean that the machine already stored the design.

## Discovery

Specify a private IPv4 /24 on your own local network. The scanner checks HTTPS
/info directly, using up to 24 concurrent probes with short timeouts. It does
not depend on ICMP and does not send files. A scan can miss a device with weak
Wi-Fi; manual IP remains available. Subnet selection is currently explicit.

## Persistent transfer queue

Jobs and PES snapshots are stored in SQLite under
$XDG_DATA_HOME/stitchhub/queue.sqlite3 (default ~/.local/share/stitchhub).
Adding a job requires the machine to be reachable to record its machine ID;
the ID is checked again before transmission. Run sends pending jobs in order
and stops if the current job needs attention. Direct send records and executes
only the requested job, using the same queue lock and persistence rules.

An interrupted send becomes uncertain on reopening the database. An uncertain
or acknowledged job blocks subsequent sends until the operator reviews the
machine. After checking the actual result, explicitly resolve the job:

    cargo run -- queue resolve 1 received
    cargo run -- queue resolve 1 not-received

The second command returns the job to pending, but does not send it. Failed
preflight jobs can also be explicitly returned to pending. A per-data-directory
file lock prevents concurrent queue operations by this application; other
clients must still be excluded. No background worker, offline enqueue, automatic
IP relocation or history cleanup is implemented yet.

## Desktop interface (initial implementation)

The native GTK/Libadwaita window follows the FigCraft layout: left navigation,
central design grid/list, lower resizable and collapsible transfer tray,
header actions and status bar. It follows the system theme and accent.
Files mode browses one directory at a time without registering a library.
Libraries mode lists persistent indexed roots; use the pin button in Files
mode to register a folder recursively. Refresh a selected fixed root to
rescan it. Search filters the currently loaded designs.

Select designs with Ctrl/Shift or select all. Add with the header or grid
button, double-click a design, or drag the selection onto the lower tray.
Register a machine by verifying its IP, or use Discover to scan private /24
link routes and recheck saved devices. Saved machines are keyed by their
reported ID and selectable across restarts. The selected registered machine
can be used for offline queue preparation; actual sending revalidates its
identity. Existing jobs retain their recorded destination IP.

The sidebar now uses a single machine card. With zero or one active
machine, it opens a floating management window; with multiple active
machines, a popover switches the destination or opens management.
Saved devices, active devices and the selected destination are independent.
Discovery lists compatible devices without automatically selecting them.
Manual verification or Connect registers/selects an identity; Disconnect
only removes it from the active set. Firmware and embroidery area are
cached from successful diagnostics. On startup and after switching the destination, the selected machine is
checked asynchronously. The card shows a spinner, a green success icon or
a red unavailable icon. Status reflects the last verification, not a
continuous connection or socket. Existing jobs
retain their original machine identity and are not reassigned by switching
the card.

The tray supports multi-selection, removal in a transaction, and moving
pending selections earlier/later. The database migrates existing jobs to
persistent positions. Sending still requires explicit confirmation and stops
on an uncertain result. File navigation includes ancestors, an editable path
and lazy expansion of child folders. Libraries can be registered with custom names, rescanned
individually or together, and forgotten without modifying original files.
The grid has size and sort controls. Network and indexing operations run
outside the GTK main thread.

Current limitations: discovery only covers private /24 link routes; the
initial real scan found no machine, but manual verification registered
a compatible machine successfully. Drag/drop and full UI queue flow need manual
validation; no new uploads were initiated in this implementation session.
No automatic directory watching, queue drag-reordering, live individual
transfer progress, advanced filters, detailed inspector or virtualized grid
yet. The folder tree is reconstructed when navigating to a directory. It shows
folders by default, with separate folder/file icons, lazy expansion and
current-folder highlighting. Settings below the machine card allow showing
files and hidden items; preferences persist locally. Click any breadcrumb
to navigate, or Ctrl+L to edit the path. Grid/list, sorting and zoom are in
a single view menu beside search. Shortcuts: Ctrl+scroll or Ctrl+plus/minus
for thumbnail size, Ctrl+A to select, Ctrl+F to search, F5 to refresh,
Ctrl+Enter to enqueue. No transfer is triggered by these view controls.

Library registration is a short metadata write, independent of indexing.
The sidebar loads independently of previews; the selected folder can be
browsed while recursive indexing is in progress. Indexing stages changes in
connection-local SQLite tables and commits the catalog atomically at the end.
WAL permits catalog reads during indexing. Registered libraries are rescanned
incrementally at startup and on explicit refresh; existing valid previews
are reused. Aggregate results are refreshed when indexing completes.

The explorer, optional tree files and library catalog share an
embroidery-extension filter (case-insensitive), including PES, PEC, PXF,
JEF/JEF+, JPX, DST, EXP, VP3/VP4, VIP, HUS, XXX, EMB, ART, OFM and other
recognized embroidery formats. Files without a decoder are listed with a
format placeholder and no fabricated metadata. Only PES/PEC have native
preview decoding currently; Brother upload remains restricted to PES.

Named libraries use the same expandable directory tree and design grid as
Files. Selecting a library or subfolder shows matrices directly in that
folder; All Libraries aggregates indexed matrices recursively and removes
duplicate paths from overlapping roots. A root may be removed from the
catalog via its right-click menu; the disk contents are never deleted.
Registering the same folder again updates its name rather than duplicating
it. The existing database is migrated without dropping its registered roots.

The transfer tray accepts native GTK file-list drags from the design grid,
optional PES entries in the folder tree and compatible external file managers.
Only local PES paths are accepted, and the current selected machine is recorded
when the files are queued. The tray highlights the drop area and displays the
number of matrices when the payload is available. Dropping prepares jobs only;
it never sends them. Empty-state text is outside the selectable flow box.
Queue buttons for selection and sending are disabled when not applicable.

## Local design library

Scan an explicit folder recursively for recognized embroidery file extensions. The SQLite catalog
and vector-preview cache live in $XDG_DATA_HOME/stitchhub/library.sqlite3
(default ~/.local/share/stitchhub). Scanning does not move, copy or modify
the original matrices. Subsequent scans reuse results when file size,
nanosecond modification time and decoder version match. Removed files are
removed from the catalog only, and directory traversal errors roll back
the scan. Symlink entries are skipped; overlapping roots are deduplicated in the aggregated desktop view.
Invalid designs remain in the catalog with an error. Search currently uses
SQLite substring matching (ASCII case-insensitive).

The inspect command reads embedded PEC coordinates, declared dimensions,
color blocks, stitch commands, jumps and explicit trim commands. It can
export a new SVG preview without overwriting an existing file. Previews use
the PEC palette, not custom PES thread charts, and do not draw jump lines.
The reader limits files to 32 MiB and one million stitch commands.
It is not a full PES object reader or a stitch-out simulator. Upload
validation remains separate and currently supports PES only.

Format references: https://github.com/EmbroidePy/pyembroidery (PecReader.py
and standard PEC color chart); ZigZag's PES writer was used to cross-check
the binary layout. No external format code is linked at runtime.

## Experimental PES upload

Use only when no other clients are transferring to the same machine.
The CLI validates the PES/PEC header and declared dimensions (not every
stitch), storage capacity and multipart request size. It sends state 3 once
and compares the returned HTTP 204 with the change in file list and memory.
It does not use state 4, whose purpose is not established. If acknowledgement
or verification fails, delivery remains incomplete or uncertain: inspect the
machine before manually permitting a retry in the queue.

## References and status

- https://github.com/tminichetti/brother-wifi-transfer/blob/main/PROTOCOL.md
  (protocol facts only; implementation written independently)
- https://github.com/simpsoka/zigzag (related interoperability project)
- Compatibility was checked against a Brother BP1530L (model 56,
  firmware 1.73, 160 x 260 mm, PEDXML v1). GET /info worked with TLS 1.2
  and the legacy cipher compatibility setting. Read retries recovered
  from intermittent timeouts; storage could be queried.
- A single PES v1 test transfer returned HTTP 204; a subsequent storage
  query found a new file with the expected byte-count change. The
  operator confirmed receipt. No duplicate upload was attempted.
  Stitch-out has not been tested.
- Discovery and persistent queue implemented. Two scans of the real /24
  found no machines (unstable Wi-Fi); manual-IP access remains available.
  19 unit tests passed, and an isolated on-disk CLI test verified recovery
  of an interrupted job, blocking the queue and explicit resolution.
  No new hardware upload was attempted with the queue.
- Local PES/PEC reader and catalog implemented. All five local test PES
  designs were decoded and indexed in an isolated database. The second scan
  reused all five records, substring search returned the expected design,
  and SVG export parsed successfully. 23 unit tests passed.
- Initial GTK/Libadwaita desktop UI compiled and launched on Niri; five
  actual PES previews rendered in the grid. 23 tests passed and Clippy
  reported no warnings. The initial empty CSS class warning was fixed;
  the revised window was launched again. No UI-driven transfer tested.
- Device registry, discovery UI, folder navigation, library management and
  batch queue controls implemented after operator feedback. 26 tests passed
  including existing queue migration, ordering, atomic removal and identity
  updates. Manual registration on actual BP1530L succeeded; subnet sweep
  did not find it. Existing confirmed transfer history was preserved.
- Machine card and floating management window implemented. The previous
  device registry was migrated; 27 tests passed including multiple active
  machines and fallback selection. The real sidebar card was clicked
  through AT-SPI and the management window opened. The latest hardware
  diagnostic timed out, so new metadata and multi-machine physical
  behavior have not been validated.
- Refined tree, breadcrumbs, consolidated view menu and preferences. Startup
  diagnostics verified the registered BP1530L and displayed 160 x 260 mm,
  firmware 1.73. A local test directory was opened and five
  designs rendered. 29 tests passed; no upload attempted in this session.
- Named library roots, shared folder navigation, aggregate deduplication,
  context removal and native file-list drag/drop implemented. 29 tests passed;
  an isolated legacy catalog migrated and indexed two real test matrices.
  The isolated graphical session showed both in All Libraries, one in the
  selected root, its subfolder, and a non-selectable empty queue.
  External drag gesture and context-menu removal still need manual validation.
  No hardware upload was attempted.
- Library registration/indexing decoupled and embroidery-format filtering
  unified. 31 tests passed. In an isolated GUI test, a new three-matrix
  library appeared in approximately 0.4 s (AT-SPI polling); the aggregate
  displayed seven entries, including a nested DST, and excluded PDF/JPG.
  PXF/JEF/DST test entries were extension-only placeholders, not decoded
  real designs. Migration of a copy of the real catalog preserved its
  one root and five PES entries. No files were uploaded or deleted.
- Next: validate UI interactions, improve discovery reliability and large
  library performance, add inspector and live queue progress.

## Development roadmap (next milestones)

- [x] Batch execution for all or selected pending jobs, preserving queue order.
- [x] Overall confirmed-job progress and per-job sending/confirmed indicators.
- [x] Safe pause between jobs; pending jobs remain available for later execution.
- [x] Confirmed jobs leave the active queue without deleting receipts.
- [x] Right-side resizable/collapsible inspector with PES/PEC preview and metadata.
- [x] Initial BP1530L hoop presets (100 x 100, 130 x 180, 160 x 260 mm),
  from https://www.brother.com.br/products/bp1530lbrdv .
- [x] Compact scaled hoop previews and fit classification (fits, fits rotated
  90 degrees, too large), using declared dimensions and decoded stitch bounds.
- [ ] Validate real selected/batch transfers and pause against the physical machine.
- [x] Drag reorder individual and grouped pending jobs.
- [x] Explicit destination reassignment for pending jobs.
- [x] Separate persistent transfer history from the active queue.
- [x] Periodic selected-machine availability checks and storage display.
- [x] Recover a registered machine at a known neighbouring LAN address and
  refresh pending queue addresses by identity before sending.
- [ ] Validate automatic discovery and address recovery on physical hardware;
  expand supported network prefixes and machine model mapping.
- [x] Inspector sequence simulation: play/pause, seek, single-command stepping,
  visual speed presets, current color block, optional jump/trim markers and hoop overlay.
- [x] Inspector zoom/pan and color-block navigation.
- [x] Decode custom PES RGB charts with PEC fallback and cache invalidation.
- [ ] Extend thread metadata and validate complex PES header variants.
- [x] Selectable hoop preset above the main preview, highlighted usable boundary,
  and expandable comparison of all three presets. The inspector stays in
  place when selection changes; multi-selection shows cached document details.
- [ ] Add interactive hoop positioning; verify
  actual machine-supported optional frames, physical safe areas and origin.
- [x] Validate queued PES geometry and known machine area before confirmation and batch execution.
- [x] Validate the exact PES snapshots and known destination area before GUI batch enqueue.
- [ ] Improve per-item compatibility guidance; a rotated preview does not
  rotate the original file. Keep strict upload preflight unchanged.
- [x] Persist reported model code and associate the observed BP1530L profile.
- [ ] Expand hoop profiles to more machine models based on documented compatibility.
- [x] Periodic automatic monitoring of registered libraries.
- [ ] Refine existing format readers and large-catalog virtualization.
- PXF remains catalog-only; decoding and conversion are intentionally out of scope.
- [ ] Package, audit and test for public release.

The inspector currently shows the explicitly labeled BP1530L reference
profile, independent of the connected machine. It compares centered
rectangular usable areas, not physical frame outlines or real positioning.
It does not modify designs or guarantee that a rotated file can be sent as-is.
The selected-batch and pause paths were tested with a simulated sender.
The desktop inspector was checked with a real 49.0 x 48.6 mm PES; all three
standard frames were shown as fitting. No physical upload was initiated in
this session. 39 automated tests passed; Clippy was clean.

The inspector keeps its width when the selection is empty, single or multiple.
Manual visibility is controlled by the header button. Hoop previews retain
original orientation and highlight the usable boundary in green or red.
The preset and expanded comparison persist across selection changes in a session.
39 tests passed and Clippy was clean. Desktop accessibility checks confirmed
constant grid width across selection changes and manual hide/reopen.
No physical transfers were initiated.

Simulation is available in the inspector for both library files and immutable
queued PES payloads. Commands are recorded only on demand, with a bounded
sequence size. Cairo caches the already rendered prefix during playback;
seeking backward or changing the hoop/overlay rebuilds that prefix.
Speed is commands per second, not estimated machine time. The simulation
uses the existing PEC command interpretation and standard color palette;
it does not alter the file or communicate with a machine.
44 automated tests passed. Desktop checks confirmed play, pause, reset,
single-step and queued-snapshot simulation with a real 5,200-command PES.
The raster regression verifies jumps are omitted from the normal stitch layer.
The optional jump/cut UI switch and hoop changes during playback still need
manual visual validation. No hardware upload was initiated.

The inspector now supports zoom from 100% to 800%, Ctrl+scroll, drag pan
and fit reset in both static preview and simulation. Static previews use
a 1024px raster; simulation rerenders its cached prefix when the camera
changes. The color picker shows the current block and its stitch count,
and seeks to the selected block boundary. Repeated RGB values remain
separate blocks. 46 tests passed and Clippy was clean. Desktop checks
confirmed zoom buttons in both modes; pointer-anchored zoom, drag pan and
color-picker interaction still need manual confirmation. No upload was
initiated.

Queue drag-and-drop now moves pending jobs before or after another pending
job. Selected groups preserve their relative order; non-pending slots
remain fixed. Dragging queued items uses a private in-process payload,
separate from external PES file drops. The queue menu also allows explicit
destination reassignment to a registered machine. The newest saved address
is resolved by identity; only pending jobs can change destination. The
payload and position remain unchanged and actual delivery still requires
the existing machine identity and capacity checks.

48 tests passed, Clippy was clean. GUI validation used a copy of the
five-job queue: individual and grouped drag reorder persisted in SQLite;
two selected jobs changed destination to a test-only registered machine.
The original queue was not changed and no upload was initiated.

Next priorities: improve discovery/reconnection and live machine storage
status, validate preflight compatibility and real batch transfer recovery,
then broaden format support and optimize large libraries.

Machine connectivity now polls the selected destination every 30 seconds.
On failure, the bounded recovery pass considers up to 32 resolved local
neighbours, at most once per two minutes per machine. A recovered address
must report the same registered machine ID; unknown identities are not
registered by the monitor. Explicit discovery prioritizes known neighbours
but still scans private /24 networks only. Pending jobs use the latest
registered address at batch start, while non-pending jobs retain history.
CLI queue add now also records the verified machine identity/address.
PEDXML storage checks and uploads share an interprocess lock; a monitor
skips storage if a session is busy. Existing per-upload identity,
capacity and duplicate-delivery safeguards remain in effect.
51 automated tests passed; Clippy and the build were clean. An isolated
GUI test with simulated curl/ip responses recovered a machine from
10.42.1.24 to 10.42.1.25 and displayed 3.00 / 4.00 MiB free. The real
machine was unreachable, and the offline card was verified. Hardware
reconnection, storage queries and multi-machine delivery remain unverified
for this change. No upload was initiated.

## Machine-specific embroidery duration and batch preflight

Each registered device can store an effective average stitch rate and
seconds per color-block change. Configure it from the machine manager
("Estimativa"). The initial editable planning values are 600 stitches/min
and 30 seconds per change, not measured performance. Brother documents a
maximum of 850 stitches/min for the BP1530L:
https://www.brother.com.br/products/bp1530lbrdv .
Unknown/unconfigured machines do not receive invented rates.
The estimate adds sewing time and changes after the first color block;
it excludes setup, operator pauses, independent jump/trim overhead and
acceleration effects. The inspector and queue display estimates for the
actual destination. Multi-selection sums unrounded known durations and
labels partial coverage; this is not elapsed time for parallel machines.
The current BP1530L was configured with the editable initial values.

Before confirmation, the GUI validates every selected pending PES payload
using its actual decoded geometry and known machine area. The core
rechecks the entire batch under its queue lock before any upload, and
each send still checks live identity, area and storage/POST capacity.
Files that cannot be decoded by the current PEC reader are rejected.
A rotated fit is not authorization to send an unrotated file.

54 automated tests passed; Clippy and compilation were clean. Real
queued PES previews displayed duration, two selected items displayed
19 minutes of aggregate estimated embroidery, and the four pending jobs
passed local preflight. The confirmation was cancelled. No uploads were
initiated; actual sewing-time calibration and live hardware verification
remain pending.

Next: separate persistent transfer history; improve verified model
profiles and compatibility warnings; decode original PES thread charts;
then broaden formats and optimize library indexing. Add measured
machine-specific timing calibration later.

Confirmed and operator-confirmed deliveries are retained in the jobs table
and excluded from the active queue. A dedicated searchable history window
and CLI queue history command display receipt details. New confirmations
record UTC Unix timestamps (shown in local time); pre-migration receipts
have unknown dates. Failed, pending and unresolved deliveries remain in
the active queue. Removal is limited to pending and failed jobs, and
uncertain deliveries still block uploads. The history retains original
payloads; retention limits, export and explicit history cleanup are future
options. Previously deleted receipts cannot be reconstructed.

56 tests passed; Clippy and compilation were clean. The GUI migration
and history search were checked against an isolated copy of the four-job
queue with one synthetic legacy confirmed receipt. No hardware upload
was initiated. The original pending jobs were preserved.
Next: verified machine model profiles and compatibility warnings,
then original PES thread charts and more format readers.

Model profiles now persist the reported numeric model code. The BP1530L
profile uses the model 56 and 160 x 260 mm area observed on the tested
device. Legacy registrations without a reported model show explicitly
labeled BP1530L reference presets until verification. Other detected models
have no hoop presets until documented. The inspector and simulation use
the selected or queued destination profile. GUI enqueue now checks every
PES snapshot and known destination area before inserting any jobs.
57 tests passed; Clippy and compilation were clean. Hardware verification
of the new model mapping is still pending.

## Original PES thread colors

Native decoding reads bounded optional PES v5/5.5/5.6/6/7/8/9/10 header
charts, using the embedded PEC block for geometry. Full charts preserve
sewing order and repeated RGB values; shorter charts map distinct PEC
indexes in first-use order, falling back to the standard chart when
entries are missing. Complex pattern sections, invalid headers and
unsupported versions safely fall back to PEC. The inspector identifies
the color source; static SVG, simulation and queued previews use the
same color mapping. Library decoder version 2 refreshes cached previews
at the next scan.

References: EduTechWiki PES format layout and MIT-licensed
https://github.com/EmbroidePy/pyembroidery (PesReader and PecReader).
59 tests passed, Clippy and compilation clean. A separately generated
PES v6 fixture using pyembroidery preserved four exact RGB blocks,
including a repeated RGB; v1 used the expected fixed chart. Both
files were indexed and the inspector labels verified in an isolated
desktop session. Header layouts for other versions are covered by
synthetic tests, not independent files. No transfer or source-file
modification was performed. Next: DST/JEF/EXP/VP3 readers.

## Tajima DST reader

Native read-only DST support shares the existing stitch geometry, SVG,
inspector, hoop comparison and sequence simulation. Three-byte records
use balanced ternary coordinates in tenths of a millimeter. Dimensions
include the origin and movement extents, including jumps. Extended TC
header RGB entries are read in order; missing colors are illustrative.
Raw jumps are preserved; trim sequences are not inferred, and sequin
commands are rejected rather than silently converted. DST cannot enter
the PES upload path. Library decoder version 3 refreshes cached metadata.

62 tests passed; Clippy and build clean. Two independently generated
PyEmbroidery DST files (standard and extended) matched dimensions
32 x 18 mm, 8 stitches and 2 color blocks. Extended RGB matched; standard
used illustrative colors. Isolated library scanning, cache reuse, both
inspector color labels and simulation single-step were verified. Real
industrial files, trim conventions and sequin support remain to be tested.
No uploads or original-file changes. Next: JEF, EXP and VP3 readers.

## Janome JEF reader

The native JEF reader uses the indexed Janome thread chart and signed
relative coordinates with the appropriate Y-axis direction. Palette entry
zero in a color-change command represents an operator stop; simulation
preserves it without changing thread block. Jump commands remain raw
movements; implicit trim sequences are not inferred. The bounded shared
geometry builder is now used by both JEF and DST. PES upload remains
unchanged; JEF+ and conversion are not supported yet.
Library decoder version 4 reindexes formerly unsupported JEF files.
The Janome palette and structure were cross-checked with the MIT-licensed
PyEmbroidery reference; its license notice is included.

64 tests passed, Clippy and build clean. Independently generated JEF
files with and without an operator stop matched 32 x 18 mm dimensions,
8 stitches, two color blocks and palette colors. Isolated library scans,
cache reuse, inspector label and simulation stop command were verified.
Physical Janome files and unusual control variants remain unverified.
No transfer was initiated. Next: EXP, VP3, then safe PES conversion.

## Melco EXP reader

Native EXP decoding shares the bounded geometry builder and illustrative
palette with DST. Signed relative stitch movements, jumps, explicit
trims and color-change records are preserved. A color-change record
with a displacement is represented as a change followed by a jump.
EXP terminates at EOF; incomplete records and unknown controls fail.
Stops and changes are encoded identically, so the reader cannot
distinguish them. INF/COL sidecars are deferred until cache signatures
can track auxiliary files; the inspector labels colors as illustrative.
Library decoder version 5 refreshes formerly unsupported EXP files.

66 tests passed; Clippy and build clean. A PyEmbroidery-generated
EXP matched 32 x 18 mm, 8 stitches, two blocks, two jumps and one trim.
Isolated library scanning, cache reuse, inspector metadata and simulation
of the trim command were verified. Real machine files and other EXP
variants remain unverified. No transfer was initiated. Next: VP3 and
safe conversion to PES.

## VP3 reader

The bounded native VP3 reader validates the nested file, design, color
and stitch blocks and their declared lengths. Single-design files with
one RGB per thread block preserve sewing order, repeated colors, short
and long movements, trims and repositioning at block boundaries. The
absolute start position combines center and block offset, rounded to
tenths of a millimeter. Long movements retain their stitch encoding;
no heuristic conversion into jumps is performed. Multi-design files,
multi-color threads and unknown control variants are rejected explicitly.
Library decoder version 6 refreshes formerly unsupported VP3 files.

68 tests passed; Clippy and build clean. A separately generated
PyEmbroidery VP3 matched dimensions 58 x 23 mm, 12 stitches, three
blocks and three trims, with identical repeated RGB colors. Isolated
library scanning, cache reuse, inspector metadata and simulation of
trim/color changes were verified. Real machine VP3 variants remain
unverified. No transfer was initiated. Next: safe offline conversion
to PES, with round-trip checks before enabling transfer integration.

## Experimental PES export

Offline conversion from PEC, DST, JEF, EXP and VP3 uses a stitch-only
PES v6 envelope with a custom RGB chart, PEC fallback indices, encoded
movements and monochrome previews. The converter requires identical
decoded positions, commands, color blocks and RGB values before writing.
No automatic rotation, scaling, repositioning, stitch subdivision or
replacement of an existing destination occurs. The source is never
modified. It rejects explicit operator stops, adjacent identical RGB
blocks, empty blocks, moving color changes, deltas outside +/-2047
units, zero dimensions and more than 127 blocks rather than silently
altering the design. Illustrative source colors remain illustrative
choices in the exported chart; they are not recovered original threads.
The PES object tree is not reconstructed. Explicit trim movements follow
PEC encoding; their jump counters may differ between formats.

70 tests passed; Clippy and build clean. Independent PyEmbroidery
re-reading verified all stitch coordinates and color-change counts
for DST, JEF, EXP, VP3 and PEC, including 4,820 stitches in a PEC
derived from a real local design. Embedded RGB matched the source
where present. Stop rejection and no-overwrite behavior verified.
The isolated GTK context menu, confirmation and file chooser produced
a byte-identical PES to the CLI. No transfer was initiated. Physical
machine acceptance and actual stitch-out remain unverified, as do
complex variants. Next: manually validate one converted PES on the
BP1530L before automatic conversion-to-queue integration; add batch
export, auxiliary thread charts and library monitoring.

## Batch PES export

Multi-select designs and right-click a selected preview to export the
selection to a local folder. The batch uses the same validated offline
converter as single-file export. Every selected source has a result;
unsupported formats, failed validations and existing destinations are
reported without interrupting unrelated conversions. Duplicate target
names are rejected for all conflicting sources. Output files are never
overwritten or silently renamed. The GUI performs conversions off the
main thread and provides progress and per-file outcomes. CLI
convert-batch returns a nonzero exit status if any file was not exported.

71 automated tests passed; Clippy and compilation clean. CLI verification
using four test files produced two byte-identical successful conversions
and two failures (unsupported JEF stop and existing PES); the existing
file was preserved. Multi-selection, context menu and confirmation were
verified in an isolated GUI session. The native folder chooser could
not be completed reliably with automated desktop interaction, so the
final GUI result window still needs manual verification. No uploads
were initiated. Physical-machine acceptance remains a prerequisite
for automatic conversion-to-queue integration. PXF remains out of scope.

## Automatic library monitoring

Registered library roots are checked in a background worker every 15
seconds while the desktop window is open, unless disabled in preferences
or a queue operation/manual index is active. A metadata comparison uses
relative paths, size, modification time and decoder version; unchanged
libraries do not decode files or write catalog rows. Changed roots use
the existing staged, transactional incremental scanner. Inaccessible
roots retain their last valid catalog and are retried. A root replaced
by a symlink to a different canonical path is rejected.

The current library view refreshes without navigating away, preserves
the search and valid selected paths, and updates the inspector using the
file revision even when its metadata is unchanged. The tree is rebuilt
when a catalog change occurs; manually expanded branches outside the
current path may collapse. The monitor covers registered libraries, not
arbitrary explorer folders, and detects embroidery-file changes rather
than empty directory changes alone. Metadata polling is not an inotify
watcher and still traverses library directories; very large catalogs
and files changed without altering their metadata remain limitations.
An unavailable filesystem that appears as an accessible empty mount
directory is not distinguishable from a genuinely empty directory.

72 tests passed, Clippy and build clean. In an isolated GTK session,
a newly added file in a nested directory appeared automatically,
removal disappeared automatically, and an externally edited selected
design updated the inspector from 8 to 3 stitches. Selection was
retained across addition and removal. The regression test also verified
that unavailable roots do not erase the catalog. No source files or
queue records from the real library were modified. Next: file
management, navigation state and large-library performance.

## Local file management

The explorer and library design context menus support renaming individual
files (preserving extensions), copying and moving single or multiple
designs into existing local folders. Invalid or preview-unsupported
designs can also be organized. GIO performs filesystem operations
without overwrite flags; regular source files are required and direct
source symlinks are rejected. Duplicate names within a batch are
rejected for all conflicting sources. Other files proceed independently,
with per-file results. A move between filesystems may use GIO's
copy/delete fallback and is not an atomic batch transaction. No
automatic deletion, replacement or renaming is performed to resolve
conflicts. Queue payloads remain independent of original paths.

Affected registered libraries are scanned immediately after successful
operations, even with automatic monitoring disabled. Catalog scan errors
are reported separately. The explorer refreshes its current folder.
Folder creation, folder moves, trash, clipboard actions and persistent
navigation history are not yet implemented. The main window refuses
normal close requests while file operations are in progress.

73 tests passed; Clippy and build clean. Isolated GTK verification
confirmed rename with extension preservation, two-file copy, and a
two-file move with one destination collision: the successful source
was moved, the conflicting source and existing destination were
preserved, and SQLite reflected the new paths. Cross-filesystem moves
and close-request behavior were not manually tested. No real library
files or queue records were modified. Next: safe folder organization,
navigation and performance.

## Folder organization

The workspace toolbar creates a subfolder in the current directory.
Directory tree context menus provide creation, renaming and moving;
library-root menus retain their separate catalog-name and unregister
actions. Physical relocation refuses the home folder, filesystem root,
registered library roots and ancestors of registered roots, existing
destinations and moves into the source tree itself. Folder moves use
GIO native moves without recursive copy/delete fallback, so cross-device
moves are rejected. No permanent deletion is introduced. Successful
operations immediately rescan affected registered libraries; navigation
inside a renamed or moved folder follows the new path when it remains
within the current library, otherwise falls back to its former parent.
The destination is entered as a local absolute path for folder moves.

75 tests passed, Clippy and build clean. In an isolated GUI session,
toolbar creation appeared in the tree; renaming a directory while
viewing a nested design preserved navigation and updated SQLite;
moving that directory into a new folder preserved the nested design
and the catalog path. Root protection, name collisions, self-nesting
and scope fallback were checked by automated tests. Cross-device
behavior was not manually tested. Real library and queue files were
not modified. Next: navigation history, clipboard, batch renaming and
trash; then performance and release preparation.

## Global machine reference and model presets

The global reference selector lives in Preferences > Machine reference.
Automatic mode follows the selected transfer destination, falling back
to a labeled BP1530L planning reference without a selected machine.
Users can choose an offline model or any registered device by stable
identity. Manual selection never modifies network destination, queue
identity or hardware preflight. Queue inspector and estimates remain
based on each job's destination. Known model presets now include
BP1430L, BP1530L, BP2150L and BP3700, without inferring network model
codes for untested hardware.

Official and optional distinct rectangular sewing areas, in width ×
height millimeters:
- BP1430L/BP1530L: 60×20, 100×100, 100×180, 130×180, 150×150, 160×260.
- BP2150L: all six above plus 100×300, 180×300, 200×300.
- BP3700: all nine above plus 200×200, 240×240, 240×360.

Sources (Brother Brazil product/accessory pages, checked December 2026):
- https://support.brother.com/g/b/colist.aspx?c=br&cao=hfemba&lang=pt&prod=hf_inovbp1430leus
- https://support.brother.com/g/b/colist.aspx?c=br&cao=hfemba&lang=pt&prod=hf_inovbp1530leus
- https://support.brother.com/g/b/colist.aspx?c=br&cao=hfemba&lang=pt&prod=hf_inovbp2150leus
- https://support.brother.com/g/b/colist.aspx?c=br&cao=hfemba&lang=pt&prod=hf_inovbp3700eus
- https://www.brother.com.br/products/bp1530lbrdv
- https://www.brother.com.br/products/bp2150l
- https://www.brother.com.br/products/BP3700BRDV
- https://solucoes.brother.com.br/bordado-livre-artesanal-ou-na-maquina

Catalogs can differ by country, and multiple physical accessories can
share a single sewing area. Rectangles represent geometric planning
areas, not verified accessory recognition or physical hoop outlines.
Model settings persist independently in preferences.json: mean ppm,
seconds per color change, and up to 24 distinct custom dimensions
within the model's maximum area. Custom sizes do not certify physical
accessory compatibility or relax transmission checks. Registered
devices retain their separate configured effective timing. Unknown
network models have no inferred official presets; select a known
offline model manually for planning. Nominal maxima are 850 or 1050
ppm; default planning estimates use 600 or 750 ppm and 30 s/change.

79 automated tests passed, Clippy clean, and build passed. Isolated GTK
verification selected BP2150L offline and saved 825 ppm, 20 seconds per
color change, and a 125.5×175 mm custom area; the inspector displayed the
new timing and simulation opened. No real device settings or library
files were altered. Physical accessory recognition and connectivity of
additional models have not been verified. Rendering many hoop previews
on very large designs needs performance testing.

Priorities for release: connectivity, conversion, performance and
scalability, UI/UX polish, security and stability, and Linux distribution.
Organization should remain simple (drag-and-drop, shortcuts and context
menus). Extra organization features and PXF decoding are out of scope.

## Connection recovery and discovery hardening

Manual Verify/Connect and automatic polling share the same address
resolution path. First query the registered IP with the short
discovery timeout. Only an exact machine ID is accepted; if necessary,
check up to 32 resolved private LAN neighbours, preferring the former
/24. If no matching identity is found, the user receives an unavailable
or changed-identity message. Multiple candidate addresses for the same
ID cancel recovery. A recovered address is persisted with a conditional
update against the old registration, preserving timing settings and
refusing to recreate forgotten registrations or overwrite a newer IP.

Explicit local discovery aggregates observations before updating the
database, rejects IDs reported by multiple distinct addresses, and
reports ambiguous identities separately. Previously saved addresses
not observed during scanning are probed concurrently with short
timeouts. Updates for unambiguous observations are transactional.
No upload is attempted by these operations. This does not authenticate
the TLS peer cryptographically, and automatic recovery remains limited
to the neighbour cache, not an unattended full-network scan.

81 tests passed, including two new regressions for identity-safe
recovery, stale/deleted registrations and duplicate observations.
Clippy and build passed. An isolated CLI/GTK test with mocked curl/ip
registered a synthetic machine, rejected duplicate identity addresses
while discovering an unrelated machine, recovered a simulated address at
startup, and recovered a second simulated address through the Verify button
after the old address reported a different identity. Selected machine identity
was preserved; simulated storage was displayed. No physical machine
was contacted or sent a design during the test. Real DHCP change,
network interruption, and additional models still require validation.


## Multi-machine monitoring

Every active registered machine is eligible for background identity
checks. A five-second scheduler starts due checks, prioritizing a new
destination and then the oldest due machine. One check runs at a time;
successful or failed checks normally become due again 30 seconds after
completion. Slow checks or many active machines may extend the interval.
Only the selected destination queries storage, using the existing
nonblocking PEDXML lock. Address recovery retains its per-device
120-second cooldown. Manager operations suspend new polls and invalidate
older UI results; verification reads the current registration before
probing and preserves conditional address updates. Destination changes
request a fresh check. The existing destination menu shows last-known
connection state, and manager row labels refresh without rebuilding rows.

83 automated tests, Clippy and build passed. A two-device simulated
GTK session using mocked curl/ip recorded identity checks for both
active devices, storage queries only for the selected device and a
failure after the nonselected device was made unavailable, while the
selected device remained reachable. Automated activation of the
multi-device popover was unreliable, so live row display and destination
switching still require manual GUI confirmation; the scheduler and
destination invalidation have unit tests. The final concurrency
refinements were validated by automated tests/build, not a second
complete GUI run. No upload or real hardware test was performed.
Physical multi-device testing, cryptographic peer authentication and
large-network discovery remain pending. No new permanent UI controls
were introduced.

## PES/PEC validation hardening

The shared decoder now rejects files without declared thread blocks,
color changes beyond the declared table, and streams without stitches.
The two-million-command limit applies to both preview and simulation
rather than only simulation. The conservative width/height used in
catalog metadata and transfer preflight now includes all relative
movements (origin, initial and final jumps, intermediate jumps and
trims), taking the maximum of declared and traveled spans. Extremely
large movement spans are rejected rather than truncated. The library
decoder cache version was bumped to 7. Geometry preview still draws
only sewn paths; surplus declared colors remain tolerated, and the
converter rejects unsupported commands or an incomplete color sequence.
This is a conservative travel-area check, not a certification of
physical positioning or stitch-out safety.

86 tests passed; Clippy and build clean. The five local reference PES
files remained readable with unchanged reported dimensions and stitch
counts. Five independent fixtures (extended DST, standard JEF, EXP,
VP3 and PEC extracted from a local PES design) were reconverted and
read by PyEmbroidery. All sewn coordinates and color-change counts
matched; RGB values matched for DST/JEF/VP3/PEC after masking the
independent reader's alpha channel. EXP has no embedded RGB, so its
illustrative palette was not compared against arbitrary reference
colors. The explicit-stop JEF was rejected without creating output.
No upload was attempted. Physical acceptance of converted PES and
trim/stop behavior still need validation; direct conversion-to-queue
integration remains deferred until hardware testing.

## Large selection responsiveness

Selection updates are coalesced after 90 ms of inactivity. Grid and
queue selection remain immediate; expensive inspector/toolbar consumers
run once for a burst of changes, and rebuilding guards avoid redundant
callbacks. Restoring selected paths uses a hash set instead of scanning
the selection for every item. A hidden inspector does not construct
selection metadata.

The selection summary uses a GTK ListView with a bounded scrollable
viewport instead of eagerly allocating every design and hoop row.
Per-row fit estimates use decoded, indexed geometry metadata (decoder
version 7 includes movement bounds) or the queued payload metadata.
No background reread is started for every selected design. The individual
inspector and preflight continue to read actual file/payload geometry.
Clicking a summary row still opens that document's details.

86 automated tests, Clippy and build passed. An isolated GUI library
with 200 copies of a 4,820-stitch reference design was selected using
AT-SPI. On the optimized build, the counter was available at 0.589 s
and the individual preview controls at 0.896 s after select-all began
(including automation overhead). 100 successive individual selections
and the inspector counter took 0.54 s in a separate run. Summary totals
(964,000 points, 400 color blocks), row activation and clearing selection
were verified. The first baseline measurement used a hidden inspector,
so no meaningful speedup ratio is reported. The test used repeated
reference designs rather than a diverse corpus. Grid thumbnails are
still eagerly rendered; full grid virtualization and thumbnail cache
are next. No actual library files or queue entries were altered.

## Viewport-driven thumbnails

The existing FlowBox preserves card selection, context menus and drag
sources. A thumbnail scheduler samples viewport changes every 60 ms
while the window is visible. It rasterizes visible and nearby SVG
thumbnails in a single background batch of up to 12, returning pixel
buffers rather than GTK widgets. A generation counter discards obsolete
results after search, folder, zoom or layout rebuilds. The 128-entry
LRU cache is keyed by path, indexed file revision and requested size;
offscreen pictures release their texture references. No new dependency
or visible permanent control was added.

87 tests, Clippy and build passed. An isolated 1,000-file library
containing copies of five local reference designs indexed successfully.
AT-SPI select-all returned in 0.001 s, the inspector counter appeared at
1.01 s and individual detail controls at 1.648 s, including automation
overhead. Verified scroll to the final file, rendered thumbnails there,
scroll back, search for a single file and clear the search. Dragging a
single file into a subfolder worked with a nine-result filtered view.
Two automated drags from the full 1,000-card view highlighted the
destination but did not move the file; this remains unresolved.
No real library or queue files were modified. No upload attempted.

The grid itself still allocates all cards and loads catalog SVG strings
into memory; only rasterization/texture residency are bounded. No
comparable baseline memory or throughput reduction was measured. Full
grid virtualization, drag validation under large catalogs and lazy
hoop rendering remain priorities.

## Drag stability and lazy inspector rendering

File and folder drag sources track the active drag. Scheduled selection
updates, inspector synchronization, thumbnail presentation and automatic
catalog refreshes are deferred during the gesture, reducing competing
layout changes. A catalog refresh that was already in flight is retried
after the drag. Existing file/queue payload formats and drop validation
are unchanged.

The inspector reads and checks geometry in a worker, retains one shared
decoded design, and rasterizes only the selected hoop or unframed
preview at 1024 pixels in a worker. Per-request serials and document
generations discard stale results. The viewport receives ordinary pixel
buffers; comparison thumbnails (84 pixels) are generated only after the
expander opens, and the resulting rows are reused when collapsed and
reopened. Simulation still decodes its command stream separately.
No extra controls or runtime dependencies were added.

The original synthetic pointer test on the 1,000-file catalog
occasionally reached an accepting folder but GTK cancelled the drag
with Error before delivery. Extending the virtual pointer lifetime
after release to 1.8 seconds produced a successful drop of matriz-0009.pes
from the full catalog. This is evidence that the full-view drop path
works, not proof that every physical drag cancellation is resolved.
The source and destination were isolated test files. Comparison rows
and simulation controls were opened successfully using AT-SPI on the
new build. 88 tests, Clippy and build passed. No comparative speedup
was measured. Full card virtualization and rubber-band scaling remain
pending; existing FlowBox gesture behavior was deliberately retained.
No real library or queue files were altered.

## Rectangle selection and initial UX polish

Rubber-band selection now updates at most once per frame during pointer
motion and applies the final rectangle on release. Child traversal
uses sibling iteration and a single coordinate translation to the grid,
rather than repeated lookup and transformation through the overlay.
The native click selection, modifier modes and drag sources are
unchanged. In an isolated 1,000-file view, a reverse empty-space drag
selected exactly the intended card; dragging across other cards did
not expand selection. Large auto-scroll gestures and queue-specific
rectangle selection still need additional manual testing.

Initial UI polish removes the permanent new-folder toolbar button.
Creation remains available through existing context menus and the
new Ctrl+Shift+N shortcut, documented in preferences. The selected
count is shown alongside the catalog total in the existing status
area instead of overwriting operation messages. A temporary folder
drop hint is cleared when the pointer leaves the target. Icon buttons
and search receive explicit accessible names.

88 tests, Clippy and build passed. AT-SPI verified the named search,
selection count for three of 1,000 files, clearing selection, a
single-result search, absence of the permanent creation button, and
opening/cancelling the new-folder context-menu dialog. The keyboard
shortcut itself was not exercised by simulated keystrokes. No real
library files or queue entries were modified. Full grid virtualization
and 10,000-file stress tests remain deferred; avoid disruptive
replacement of the gesture implementation before release. Next focus:
polish existing UI/UX, then security/stability and Linux packaging.

## Folder tree continuity and initial local safety review

Keep up to 256 recent expanded folder paths in memory, scoped by library
root or filesystem browsing mode. Navigation and catalog refresh
rebuild the tree without losing other expanded branches. Explicit
collapse remains respected unless the current path must be revealed.
Folder relocation remaps recorded descendant paths within their original
scope; paths moved outside that scope are discarded. Detached or stale
asynchronous child-list results are ignored. No new visible controls.

Batch matrix operations now use the same directory validation as folder
operations, rejecting a symbolic link as the final destination directory.
This is not a complete defense against concurrent filesystem changes
or symlinks in ancestor components. Existing non-overwrite rules remain.
Preferences are saved via an exclusively created same-directory temporary
file with mode 0600, file sync and atomic rename; existing temporary
links are not followed. The containing directory is not fsynced.

90 tests, Clippy and build passed. In an isolated GTK library with two
nested branches, navigation preserved both expanded branches; explicitly
collapsing one was respected when navigating to the other. An external
file addition triggered automatic catalog refresh and both expanded
branches remained visible. The GUI test ran before the final local
filesystem safety changes; those changes were covered by automated
regression tests. No real files or queue entries were altered.
Network peer authentication, comprehensive transport and parser audit,
and physical-machine validation remain pending. Full grid virtualization
remains deferred.

## Viewer and machine discovery UX

The viewport uses the inspector width to grow its preview height
between 248 and 560 px. An expand action opens a resizable modal
preview with independent zoom and pan, sharing the current immutable
pixel buffer rather than decoding the file again. The enlarged preview
is a raster snapshot (1024 px), not a new embroidery editor or
enlarged simulator. Hoop recommendations prefer the smallest area
that fits in the current orientation, then the smallest rotated fit;
they do not rotate or modify the design. Comparison rows select
their corresponding hoop in the existing dropdown and simulation.

The destination card is more compact; firmware and model details
remain in its tooltip and manager. The same quick-switch popover
is used for one or more active devices; selected destination comes
first, followed by available devices. The manager remains reachable
from the popover, or directly when none are active.

Discovery now deduplicates all saved and local /24 host addresses
before a bounded concurrent sweep. Saved addresses and resolved LAN
neighbours are prioritized. Progress displays completed addresses
and compatible replies, not final unique registered machines. Cancel
stops scheduling actual probes, waits for in-flight probes, discards
partial results and rolls back registration if cancelled before commit.
Closing the manager requests cancellation. No larger subnets, IPv6
or new machine protocols were introduced. TLS peer authentication
remains pending.

92 automated tests, Clippy and build passed. An isolated GTK session
with mocked curl/ip verified the recommendation (100x100 mm),
large preview opening and zoom at 125%, selecting a 160x260 mm
comparison row updated the dropdown and simulation opened.
Two simulated devices verified cancellation without registering the
second device, successful subsequent discovery with both displayed,
connection of the second device and quick switching back to the first
with both remaining active; database selection was checked. No real
machine or user's catalog was modified during validation. Hardware
and network authentication checks remain pending.

## Publication checkpoint

This development batch was prepared with AI assistance. The source
checkpoint includes the accumulated organization, planning, connectivity,
validation and responsiveness changes. Physical-machine validation,
cryptographic peer authentication, complete grid virtualization and
Linux release packaging are still pending. Future UI work should favor
short native transitions, frame-paced interactions and the system motion
preference rather than decorative animations or additional controls.

## Native preview transitions

Newly rendered thumbnails and inspector previews fade in using a
140 ms Libadwaita animation. Cached thumbnails remain immediate.
Animation targets are weak references; active thumbnail fades finish
before eviction or a grid rebuild, and superseded inspector fades
finish before the new image is presented. GTK Stack crossfades
(120–150 ms) cover path editing, selection summary/detail and
preview/simulator switching. No grid layout animations, dependencies
or controls were added. The native animation APIs follow the GTK
system animation preference; a separate reduced-motion GUI test has
not been performed.

All 92 tests, Clippy, formatting and locked build passed. AT-SPI
verified preview/simulator round-trip and summary/detail switching
with an isolated five-file catalog. GDK emitted a nonfatal Vulkan
suboptimal-swapchain warning during the GUI session; no crash or
functional failure was observed. Frame-time improvement and visual
animation smoothness were not quantitatively measured. Camera zoom
and panel transitions remain candidates for separate refinements.

## Interruptible preview zoom

The static preview and enlarged viewer animate camera zoom over 120 ms
with native Libadwaita easing and system animation preferences. The
requested camera accumulates zoom input separately from the rendered
camera; a new command retargets from the current frame, and panning
interrupts the animation immediately. The simulator deliberately keeps
direct zoom because camera changes rebuild its stitch raster.

93 tests passed, including a new interpolation and anchor regression.
Clippy, locked build and formatting passed. An isolated GUI session
verified three rapid virtual-pointer clicks (195% final zoom), reset and
enlarged viewer zoom. Rapid AT-SPI activations were coalesced by the
button activation path in testing, so the repeated-click test used
Wayland pointer events instead. Frame times, reduced-motion settings
and physical touchpad gestures have not been measured.

## Folder and panel transitions

Directory rows use native GTK Revealer slide transitions (150 ms)
after asynchronous children finish loading. A collapsed branch does
not reopen when an outstanding load completes; remembered expansions
are restored without animation. New transitions are skipped during a
file drag. File rows no longer allocate empty nested containers.
Reopening the inspector and transfer queue fades their existing content
in using the shared 140 ms animation; closing them and repositioning
the split remain immediate to avoid repeated layout of the main grid.
No new controls or dependencies.

93 tests, locked build, formatting and Clippy passed. In an isolated
two-branch library, AT-SPI verified expanding, collapsing, reopening
and retaining sibling expansions across navigation, queue collapse
and reopening, and four inspector toggles. The final file-row allocation
cleanup was subsequently compiled and tested. No animation frame timing,
reduced-motion configuration or drag during an in-progress transition
was tested. A nonfatal Vulkan suboptimal-swapchain warning was observed.

## Frame-paced simulation

Playback now uses the GTK frame clock and elapsed time, with fractional
command accumulation rather than fixed 40 ms batches. Catch-up after a
stall is capped at 100 ms of commands to avoid excessive work in one
frame. Unmapping the simulator pauses it and invalidates the previous
playback callback. Design bounds and dimensions are calculated once
when building the simulation instead of on each camera change.
The existing progressive raster preserves command order and rendering;
large backward seeks and zoom changes still rebuild the visible raster.

94 tests passed, including frame-rate-independent command accumulation
at simulated 25/60/120/144 Hz and bounded stall recovery. Clippy,
locked build and formatting passed. An isolated GUI test using a
4,834-command reference design advanced 549 commands at 500/s in a
roughly 1.1-second run, verified pause, switching away and back,
and restarting from the end. This measures progress, not actual FPS.
No large-design seek or physical-device tests were performed.

## Drag target feedback

Folder and queue target background colors transition over 100 ms
using GTK CSS. Acceptance, border indicators and drop geometry remain
immediate. An isolated pointer drag into a subfolder successfully moved
the test PES file; the queue-specific drop path and reduced-motion
settings were not separately tested. 94 tests, locked build, Clippy
and formatting passed. No dependencies or controls were added.

## Connection indicator polish

The destination card and manager use the same connection-state
classification. A verified machine stays available during routine
polling; the spinner and icon are updated only when the selected
identity or displayed connection state changes. The available label
fades in over 140 ms on a new connection state. Unavailability,
unknown status and the initial checking indicator remain immediate.
No change to transfer validation, discovery or polling frequency.

95 tests, locked build, Clippy and formatting passed. An isolated
two-device GTK session with mocked curl/ip verified availability,
loss of the selected machine, preservation of both registrations,
automatic recovery and updated storage. No physical transfer was
attempted. An independent mapped Libadwaita animation test confirmed
that the shared native fade primitive completes immediately with
gtk-enable-animations=false. The desktop overrode the isolated
settings.ini, so a full reduced-motion GUI session was not verified;
CSS transitions, frame timing and large-catalog animation stress
tests remain unmeasured. No global desktop settings were changed.
A nonfatal Vulkan suboptimal-swapchain warning persisted.

This completes the initial native interaction polish. The next
priority is transport safety and packaging; keep the existing
machine TLS compatibility exception documented until peer
authentication can be validated on hardware.

## Compact inspector and preview framing

The inspector prioritizes the image, dimensions, three essential
metrics, hoop selection and collapsed technical information. The
sidebar preview and simulator have a fixed 248 logical-pixel height;
the enlarged preview can grow with its window. The inspector renders
a tighter rectangular frame with aspect-preserving rasterization
and fit-to-viewport scaling. Catalog and comparison thumbnails keep
their square frames. Selected hoops retain their complete boundaries
and overflow indicators. The cloth background fills the canvas and
a rounded Cairo clip preserves its 9-pixel corners, including at zoom.

96 tests, Clippy, locked build and formatting passed. Isolated GUI
measurements before the corner fix showed the same 279x248 allocation
before and after selecting the 160x260 hoop. After the corner fix,
a screenshot confirmed the rounded, nearly full-area free preview.
The exact original dropdown-opening resize trigger was not isolated.
Wide and tall design geometry and zoomed corner clipping have not
been separately exercised in the GUI.

## Viewer modes and selection layout

Preview and simulation share an explicit mode switcher and hoop
selector. Matrix properties, hoop comparisons and technical details
belong to the preview page only; simulation retains its own timeline,
transport, speed, color navigation and travel options. The expanded
viewer supports both modes with an independent playback position and
the hoop captured at opening. Opening it pauses sidebar playback.
The selection tab follows Matrix, and individual hoop fit tiles are
always visible in each virtualized summary row. Single-click selects
a row without switching tabs; double-click opens the matrix details.

96 tests, locked build, Clippy and formatting passed. Isolated
AT-SPI checks confirmed expanded playback and mode changes before
the final layout adjustment, then confirmed that the final simulator
hides preview properties, returning to preview restores them, and
the selection page exposes compatible and incompatible hoop sizes.
The options popover was not successfully activated through AT-SPI;
its travel toggle still needs a manual check. Expanded playback
starts independently rather than transferring the exact playback
position.

## Selection summary polish

Batch totals share the preview's three-column metric layout, with
explicit partial-data notices. Per-document rows have separators,
consistent spacing and compact hoop cells with dimension labels and
distinct fit/rotation/error icons; a single legend explains the
symbols. Full status text remains in tooltips and accessibility
properties. Technical details are still expandable. The list remains
virtualized and bounded, with a reduced minimum height.

96 tests, locked build, Clippy and formatting passed. An isolated
two-file session verified the metric labels, legend and visible
hoop sizes, and a screenshot confirmed the compact arrangement.
AT-SPI did not expose the original composite cell label; the final
build assigns the status to the size description and icon label.
Those final accessibility properties have not been independently
retested. No real files or queue entries were changed.

## Privacy and transport hardening

The local application data directory must be a real directory with no
group or other access. Existing shared directories are rejected instead
of silently changing their permissions. Diagnostic responses must return
HTTP 200, and multipart filenames are validated again at the upload
boundary. Inherited TLS key logging is disabled for the curl child
process; the existing response limit is checked before parsing. The
legacy machine TLS certificate exception remains unchanged: use only
a trusted local network, and do not expose machine services to the
internet. No inbound application listener or telemetry endpoint is
implemented.

99 tests, Clippy, formatting and locked build passed. Isolated CLI
checks used a synthetic machine response to verify accepted HTTP 200,
rejected HTTP 302, disabled inherited key logging, private directory
creation and rejection of a shared directory. No physical transfer or
external network scan was performed. Public examples and historical
fixtures are synthetic; avoid publishing logs, screenshots, database
copies or machine identifiers. AI-assisted development.

## Stability candidate validation

The integrated candidate combines the lazy catalog and virtualized grid work,
reader input hardening, single-window activation, the README refresh and Linux
CI configuration. The reader regression cases exercise truncated and mutated
PES/PEC, DST, JEF, EXP and VP3 inputs in metadata, preview and simulation modes.

On CachyOS, 106 tests, Clippy with warnings denied, formatting, locked debug and
release builds passed. An isolated GTK session verified reactivation without
creating duplicate main windows. With a synthetic catalog of 3,000 PES files
(16 distinct generated designs), the application opened the catalog, filtered
to the last item, displayed its preview and properties, sought to command 500
in the simulation, and restored the full catalog while preserving selection.

One sequential debug-build CLI benchmark on that catalog compared the upstream
baseline (with only the activation fix) to the candidate. Initial scans took
2.48 s and 0.54 s, respectively; unchanged scans took 0.06 s and 0.05 s.
Directory disk usage was 72 MiB and 664 KiB. These are local observations, not
general performance guarantees. No physical-machine transfer was performed.
GitHub-hosted CI and packaging have not yet been validated. A nonfatal GDK
Vulkan swapchain warning was observed on this Wayland desktop.
AI-assisted development.

## Library catalog export and studio

Libraries, current catalog views and multi-selections open the "Estúdio do
catálogo" inside the main application window, with a back button returning to
the catalog. Its layout keeps a central live preview with navigation and a
right inspector with two tabs: "Catálogo" for title, price per thousand
stitches, client/internal mode, format, layout, grid columns, card size and
filename; and "Aparência" for ready-made presets and custom page/card
backgrounds.

The appearance tab offers twelve presets with coordinated vertical gradients,
card and preview colors, text colors, title/body fonts and baked-in decorative
compositions: Clássico, Rosa, Azul, Bege, Lavanda, Verde, Outono, Páscoa,
Natal, Ano Novo, Marinho and Papel. The Ano Novo preset uses a midnight-blue
gradient with a restrained gold composition (corner ornaments, crescent moon,
stars and sparkles), avoiding noisy confetti. Users can also override page and
card backgrounds with a solid color or a local image; PNGs with transparency,
JPEGs and SVG files are loaded and composited over the chosen background color
or preset gradient. The separate element/layer editor was removed to keep the
studio focused.

The Client mode omits technical stitch counts, while the Internal mode shows
stitch counts, color counts and an estimated embroidery time alongside
dimensions, values and control information. When a price per thousand stitches
is entered, each design receives a calculated Brazilian-real value based on its
stitch count. Grid layouts adapt their reserved detail lines to the mode and
price, and Compact/Standard/Large card sizes let the user use page space
efficiently. Unsupported or invalid entries are omitted, while recognized
formats without a decoder appear as format placeholders. PDF output is
vector-based, and image exports publish a numbered folder atomically without
replacing existing results.

The preview keeps every matrix in place, marks active designs with a green check
badge, dims excluded designs with an exclusion badge, outlines the current
selection and reports the focused design's value, state and page in the status
line. Left click only selects a design (it never changes inclusion); Ctrl+click
toggles selection; Shift+click selects an inclusive range from the reference
item; Ctrl+Shift+click adds a range. Right click opens a menu to include or
exclude the selected design or interval (or clear the selection). Page Up/Page
Down navigate pages, Ctrl+A selects all items and Ctrl+Shift+A clears the item
selection when a text field is not active. Selection badges, outlines and
exclusion dimming are preview indicators only and are never rendered into final
export files.

Preview performance separates cached base-page textures from selection
overlays. A base page (including preset decorations and custom backgrounds) is
rendered once per generation/layout/page and reused; the next page is prefetched
in the background after a render. Selection, inclusion and right-click actions
only repaint lightweight card overlays over the cached page texture, without
reloading designs or re-encoding the page. Decoded designs are cached per item;
appearance, title, mode and price changes invalidate the base page cache
deliberately.

126 tests, Clippy with warnings denied, formatting and locked builds passed. The
automated catalog tests cover pagination, inclusion toggling, client/internal
modes, card densities, title changes, price parsing and value formatting,
preview caching, preset rendering/export differences, SVG loading with
transparency, PDF page counts, PNG/JPG image sets, invalid names, duplicate
destination protection and cancellation cleanup. The studio was not manually
exercised in a GUI session; physical print output and very large library memory
use were not measured.

## Studio pricing, characteristics and measurement controls

The "Catálogo" tab now groups catalog pricing separately from layout. Besides
the price per thousand stitches, the studio exposes optional minimum and
maximum prices that clamp every calculated design value, a switch to round each
value to the nearest whole Brazilian real, and an optional average-price line
in the catalog header calculated from the active designs after applying
limits and rounding. Invalid values or a minimum above the maximum are marked
in the fields and do not replace the last valid range.

A new "Informações exibidas" group selects which characteristics are rendered
in grid, list and single-design layouts: dimensions, color count, stitch count,
estimated time, file extension and value. When enabled, the file extension is
shown at the end of each matrix name (for example `matriz-01.pes`) instead of
as a separate technical label. The selector is independent of the
client/internal mode, but changing mode resets the selector to that mode's
defaults only while the user has not customized it. The "Tamanho" group chooses
millimeters or centimeters and optionally rounds dimensions to whole units in
the selected unit.

128 tests, Clippy with warnings denied, formatting and locked checks passed.
The new studio controls were validated through catalog unit tests and
rendering-preview comparisons; no manual GUI session or physical print was
performed.

## Studio pricing automation, typography and sidebar navigation

The pricing page now supports an optional automatic per-thousand mode. When
enabled, the catalog derives the marginal per-thousand rate from the active
matrices' minimum/maximum stitch counts and the configured minimum/maximum
prices, maps each active design between those extremes, and updates when
inclusion or price limits change. The manual rate is preserved and restored
when the automatic mode is disabled; a live summary shows either the calculated
or manual rate. Invalid ranges are still rejected and highlighted.

Catalog title and description are now separate editable fields. The description
controls the subtitle line below the title, replacing the automatic
mode/count/page summary when filled; when empty, the automatic summary remains.
Title and description have independent size and color controls, and matrix
cards expose independent title/detail label sizes and colors. Each displayed
characteristic—dimensions, color count, stitch count, estimated time, price and
file extension—also has its own color, selectable next to its visibility switch
in the Exibição tab and applied across grid cards, list rows and single-design
pages. Presets initialize these colors from their coordinated text palette.
Grid card metrics recalculate to fit custom label sizes.

The studio sidebar is split into five focused tabs—Catálogo, Preços, Exibição,
Textos and Aparência—keeping related settings together and reducing long
vertical scrolling. Pricing, visibility/units, header and card typography, and
background/preset settings each have dedicated pages with concise hints.

130 tests, Clippy with warnings denied, formatting and locked checks passed.
The automatic pricing and typography changes are covered by catalog rendering
and preview-cache tests; the reorganized sidebar was compiled and exercised
only through the existing tests, without a manual GUI session.

## Collapsible value controls and label templates

Each visibility switch in the Exibição tab now exposes a collapsible settings
popover instead of a standalone color button. The popover controls the
individual color, font size and text template for dimensions, colors, stitches,
estimated time, value and file extension. Sizes and colors are applied across
grid cards, list rows and single-design pages; extension styling applies to the
suffix appended to the matrix name.

Labels now support named token templates. `price_label_template` is editable in
the Preços tab and in the value popover, and real-time previews are shown for
each template. Supported tokens are `{price}`, `{stitches}`, `{dimensions}`,
`{width}`, `{height}`, `{colors}`, `{time}`, `{title}`, `{name}` and
`{extension}`; `{{` and `}}` escape literal braces. Templates are rendered
after the pricing engine, tokens that are unknown or empty are omitted safely,
and whitespace is normalized. Templates are also available for the other
characteristic labels, the extension suffix and the optional general card
description line (`card_description`), including per-item live previews.

131 tests, Clippy with warnings denied, formatting and locked checks passed.
The template engine, safe fallback, extension templates, per-value sizes and
live-preview helpers are covered by catalog tests; the new popover widgets were
compiled but not exercised through a manual GUI session.
