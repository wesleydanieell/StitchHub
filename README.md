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
No system TLS settings are changed. Do not use over an untrusted network.

## References and status

- https://github.com/tminichetti/brother-wifi-transfer/blob/main/PROTOCOL.md
  (protocol facts only; implementation written independently)
- https://github.com/simpsoka/zigzag (related interoperability project)
- Hardware target: Brother BP1530L. Physical verification pending.
- Next: verify identity and storage on hardware, implement explicit discovery,
  then validated PES transfer with uncertain-delivery handling.
