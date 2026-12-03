# StitchHub (working title)

Experimental Linux embroidery library and transfer client. Phase 1 implements
read-only Brother WLAN diagnostics in Rust; no upload, deletion, or sewing control.

## Run

Requires Rust and curl with OpenSSL-compatible TLS.

    cargo run -- info 10.42.1.50
    cargo run -- status 10.42.1.50
    cargo test

Replace the example IP with the machine's actual address. Connect only to a
trusted local network. The machine uses an untrusted self-signed certificate;
the current diagnostic transport does not authenticate its identity cryptographically.
The diagnostic connection explicitly uses TLS 1.2 and OpenSSL security
level 1 for compatibility. No system TLS settings are changed. Do not use over an untrusted network.

## References and status

- https://github.com/tminichetti/brother-wifi-transfer/blob/main/PROTOCOL.md
  (protocol facts only; implementation written independently)
- https://github.com/simpsoka/zigzag (related interoperability project)
- Hardware: Brother BP1530L (model 56, firmware 1.73, 160 x 260 mm,
  PEDXML v1). On 2026-12-03, GET /info returned valid JSON using
  curl with TLS 1.2 and DEFAULT:@SECLEVEL=1. Subsequent CLI requests
  timed out; ping received 1 of 4 replies. Storage is not verified.
  No files were uploaded or deleted.
- Next: diagnose intermittent connectivity, verify the Rust CLI and storage
  on hardware, implement explicit discovery,
  then validated PES transfer with uncertain-delivery handling.
