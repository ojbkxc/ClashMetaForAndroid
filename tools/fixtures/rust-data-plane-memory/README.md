# Pinned Meow in-memory route/relay fixture (opt-in)

This host-only candidate links the actual upstream Meow
`5ace53975cb654b8d26b7359bbe7390cb2c7ef61` source libraries with a one-use
bounded Tokio duplex transport. It does **not** execute the official CLI,
listen on TCP, attach TUN, import profiles, use real endpoints, enable
network access, or measure performance. No APK/FFI/default host feature or
dependency changes.

The actual upstream `meow-listener/tests/http_connect.rs` and
`socks5_handshake.rs` exercises real local TCP listeners, which cannot be
independently confined in an ordinary CI network namespace. The existing
Unix-only control fixture remains unchanged. This smaller independent
test uses the upstream `meow_tunnel::tcp::route_inbound_tcp<C>` with
ordinary `AsyncRead + AsyncWrite` streams; the **real** rule table chooses
a fixed synthetic memory leaf by destination port, relays the pre-read
prefix and request to the peer, propagates the upload half-close, relays
a distinct peer response under bounded backpressure, and records exact
per-flow and global counters. The actual built-in REJECT adapter (with a
thin registry trait wrapper) is selected for a second wrong-port flow.
Rule-match counters, EOF and unchanged traffic counters distinguish
actual REJECT from a silent DIRECT fallback. The actual active connection
must disappear after completion. Only the memory adapter itself and the
fixed test peer are synthetic; no alternate routing implementation.

## Verification

Use a native non-root Linux x86_64 worker with zero capabilities. This
fixture reuses the existing
`tools/fixtures/rust-region-private/deny_network_linux_x86_64.c` filter,
not the control-only runtime's filter; no changes to either. The existing
filter denies socket creation, socketpair, connect, bind, listen, accept,
network send and io_uring setup, verifies kernel EPERM before exec, and
closes inherited descriptors. The runner gives only file/null stdio to
the wrapper. No fallback direct execution if this gate fails.

The runner requires a separate exact, clean upstream checkout (no
modified upstream file or Cargo.lock), native Rust 1.100.1 and an
independently populated locked Cargo cache. A review-approved build job
may fetch the exact upstream source and locked dependencies first; the
script itself builds `--locked --offline --no-default-features -p
meow-tunnel --lib` into a fresh private target. It links the precise
libraries emitted by that Cargo invocation (reject ambiguous/missing/
wrong-path outputs), not anonymous libraries from other builds. Build
and receipt are separate from any Android or product release. The
actual probe is bounded by both its Tokio deadline and an external
timeout. No binaries are published.

```sh
bash tools/fixtures/rust-data-plane-memory/run_pinned_meow_duplex_probe.sh \
  /absolute/clean/pinned-meow-source
```

The source candidate has been checked against the pinned upstream API
and parsed/formatted with actual Rustfmt 1.100.1; the script passes
`bash -n`. Native compilation/linking and actual execution are still
required before any success receipt may be reported. A host build/test
pass means a fixed synthetic source-level memory route and relay only,
never official binary, TCP/SOCKS/HTTP listener, device VPN or production
data-plane readiness. ARM64 requires a separately reviewed architecture-
specific socket-denial gate and native build/test, not this x86_64 runner.
