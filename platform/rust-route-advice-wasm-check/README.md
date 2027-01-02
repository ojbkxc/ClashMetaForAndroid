# Optional unsigned compiled-guest check

Build and normalize `rust-plugin-route-guest` using the existing export normalizer. Set `ROUTE_GUEST_WASM` to the exact output and run `cargo test --locked`. Restrictive independent Wasmi 2.0.6 fixture exercises empty, small and maximum-size inputs under 1M fuel and 8 pages, comparing bytes to the native oracle. No signed worker, production trust, UI or execution capability. Missing compiler artifact is failure rather than a skipped pass. Base graph does not depend on this crate.
