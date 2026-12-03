# StitchHub (working title)

Experimental Linux embroidery library and transfer client. Phase 1 implements
Brother WLAN diagnostics and experimental single-file PES upload in Rust;
no deletion or sewing control.

## Run

Requires Rust and curl with OpenSSL-compatible TLS.

    cargo run -- info 10.42.1.50
    cargo run -- status 10.42.1.50
    cargo run -- send 10.42.1.50 design.pes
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

## Experimental PES upload

Use only when no other clients are transferring to the same machine.
The CLI validates the PES/PEC header and declared dimensions (not every
stitch), storage capacity and multipart request size. It sends state 3 once
and compares the returned HTTP 204 with the change in file list and memory.
It does not use state 4, whose purpose is not established. If acknowledgement
or verification fails, delivery remains incomplete or uncertain: inspect the
machine before manually repeating a send. No durable queue exists yet.

## References and status

- https://github.com/tminichetti/brother-wifi-transfer/blob/main/PROTOCOL.md
  (protocol facts only; implementation written independently)
- https://github.com/simpsoka/zigzag (related interoperability project)
- Hardware: Brother BP1530L (model 56, firmware 1.73, 160 x 260 mm,
  PEDXML v1). On 2026-12-03, GET /info returned valid JSON using
  curl with TLS 1.2 and DEFAULT:@SECLEVEL=1. Subsequent CLI requests
  timed out; ping received 1 of 4 replies. After adding read retries,
  the Rust CLI status command recovered from a 15s timeout and returned
  4,194,304 of 4,194,304 bytes free, with no files listed. No files were
  uploaded or deleted.
- Next: implement validated PES transfer with uncertain-delivery handling,
  then explicit discovery. Wi-Fi remains intermittent.
