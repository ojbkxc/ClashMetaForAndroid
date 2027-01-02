# Optional unsigned compiled-guest check

Build and normalize `rust-plugin-route-guest` using the existing export normalizer. Set `ROUTE_GUEST_WASM` to the exact output and run `cargo test --locked`. Restrictive independent Wasmi 2.0.6 fixture exercises empty, small and maximum-size inputs under 1M fuel and 8 pages, comparing bytes to the native oracle. No signed worker, production trust, UI or execution capability. Missing compiler artifact is failure rather than a skipped pass. Base graph does not depend on this crate.

The optional evaluate_smart_route kernel now takes only a signature-verified pack,
a negotiated smart_route_advice offer and reviewed rows. It reuses rank's private
interpreter implementation, enforces the narrower route ceiling and compares the
result byte-for-byte against the native oracle. The deterministic signed fixture
is not publisher trust. This is not an OS-isolated worker or installed execution
path: a future supervisor must bind current consent, signed installation, scope
and cancellation, pass a bounded typed wire, and kill/reap at a preemptive deadline.
No default host, plugin manager, proxy core or APK depends on this check crate.
