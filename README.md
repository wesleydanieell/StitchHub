# StitchHub (working title)

Experimental Linux embroidery library and transfer client. Phase 1 implements
Brother WLAN diagnostics, local network discovery and persistent sequential
PES transfers in Rust; no deletion or sewing control.

## Run

Requires Rust, SQLite 3 development headers and curl with OpenSSL-compatible TLS.

    cargo run -- info 10.42.1.50
    cargo run -- status 10.42.1.50
    cargo run -- send 10.42.1.50 design.pes
    cargo run -- discover 10.42.1.0/24
    cargo run -- queue add 10.42.1.50 design.pes
    cargo run -- queue list
    cargo run -- queue run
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
- Next: validate discovery and queued transfers with reliable Wi-Fi, then
  implement library metadata, PES preview and a native Linux UI.
