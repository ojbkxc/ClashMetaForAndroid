# Pinned Meow VLESS provider pin refusal (fixture-only)

This opt-in candidate patches a disposable checkout of Meow `5ace53975cb654b8d26b7359bbe7390cb2c7ef61` using Rust 1.100.1. It is **not** a production core, a new upstream dependency pin, a desktop/Android release, or proof that VLESS certificate pins work. It is mutually exclusive with the experimental pin-enforcement patch in the earlier `meow-vless-cert-pin` fixture until that experiment's actual synthetic TLS receipts are established.

## Scope

- VLESS native nodes with authored `fingerprint` or `cert-fingerprint` cannot be constructed (including null, malformed, skip-cert-verify true/false and Reality combinations). These are peer certificate pins, never `client-fingerprint`.
- Static and provider adapters converge at `parse_vless`. Native provider YAML payloads are converted to maps. After the provider's existing node filters/overrides, a declared pin is a terminal candidate failure even in lenient mode instead of committing a partial replacement or constructing a pin-ignoring node.
- The VLESS share-link decoder rejects nonempty `pinSHA256`, `pin-sha256`, `pin_sha256`, `pcs`, `hpkp`, `fingerprint`, `cert-fingerprint` parameters. Duplicate pairs, case and percent decoding cannot mask pin declarations; empty placeholders are not requests to pin. `fp` remains the existing uTLS selector. An unsupported VLESS pin in a mixed share-link batch is terminal; malformed unrelated links keep the existing behavior.
- The existing provider ingestion commits only after successful parse and writes the cache afterward, so failed candidate refresh leaves the old slot/cache untouched. No new fetches, health checks, provider type restrictions, cache writes, rule changes or dependencies. File provider source changes made externally are not undone; an already invalid cache is not rewritten or deleted.
- A filtered-out YAML pin row does not produce an adapter (existing filter semantics). URI rejection occurs during decoding before provider filters.
- Do not claim all native protocols support pinning. This patch is VLESS-only, with exact fixture alias set. It does not repair issues in VMess/Trojan/other protocols, dynamic subscription contribution management or different pin formats. A provider's selected routes may legitimately fail over as configured; no changes to group/route choice.

## Actual tests intended

`run-native-fixture.py --source /path/to/existing/meow-rs` requires a caller-created loopback-only Linux network namespace, existing pinned source and cached dependencies. It clones locally, checks exact Git blobs, applies patch with whitespace/error validation, and runs only the four named native unit tests via `cargo --locked --offline`. It never changes the source checkout.

Tests exercise:
1. Actual static VLESS parser normal no-pin (TLS, explicit skip true/false) and refused native pin keys.
2. Actual provider URI decoder with fp=chrome, mixed raw/Base64 feed pin aliases, ambiguous duplicate/empty keys.
3. Actual existing HTTP provider against loopback synthetic server: successful no-pin load, rejected YAML and URI pin refresh in strict and lenient modes, exact cached prior bytes, same live member `Arc`, unchanged update time, successful ordinary subsequent refresh.
4. Actual file/inline provider and HTTP cache fallback after synthetic 503, normal and pin shapes; previous live file provider preserved on failed refresh, external file and preexisting cache not rewritten.

No actual proxy destination is dialed and no real subscription is used. Ordinary provider phase does existing loopback HTTP only. Native source patch cannot be activated based solely on this file. Actual Cargo/production builds and TLS tests remain pending until run and verified; validate both desktop AMD64/ARM64 and Android separately before removing any gate. Parent must also review other dynamic native routes (including subscriptions), selected route reporting and exact pinned build integration.

Pinned source links:
- https://github.com/meow-rs/meow-rs/blob/5ace53975cb654b8d26b7359bbe7390cb2c7ef61/crates/meow-config/src/proxy_parser.rs
- https://github.com/meow-rs/meow-rs/blob/5ace53975cb654b8d26b7359bbe7390cb2c7ef61/crates/meow-config/src/proxy_provider.rs
- https://github.com/meow-rs/meow-rs/blob/5ace53975cb654b8d26b7359bbe7390cb2c7ef61/crates/meow-config/src/provider_payload.rs

## Optional isolated CI and parser-only triage

The manual-only `.github/workflows/meow-provider-pin-refusal-fixture.yaml` runs the complete fixture on native GitHub-hosted Linux AMD64 and ARM64. Public pinned source and build dependencies are fetched *before* isolation; actual build/test is `--locked --offline` inside a fresh loopback-only network namespace. Root in that disposable runner configures only that namespace's loopback interface, then drops to the ordinary runner UID/GID with no privilege escalation and no inherited token environment. Setup/test failures fail the job; there is no ordinary-network fallback or release/upload operation.

For a local namespace with loopback unavailable (e.g. a sandbox forbids setting lo UP), use `--parser-only` in that already-isolated namespace. This runs exactly the two non-dial static parser and URI decoder tests, reports **2/4**, and never claims the HTTP/file/cache suite passed. Do not relax the namespace requirement to run the full fixture.
