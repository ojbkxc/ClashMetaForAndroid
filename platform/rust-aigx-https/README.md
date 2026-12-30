# AIGX optional loopback HTTPS integration fixture

This deliberately separate optional host crate follows the product design and
existing hardened `rust-aigx-connector`. **Default features are empty.** With no
feature, `cargo tree --no-default-features --edges normal` reports only this
crate; no TLS, connector, JSON, socket code or runtime dependency is selected.
Neither the normal Rust/Go engine, APK, TUN/data plane, UI nor another shared
production crate depends on it. Nothing is installed or starts automatically.

`loopback-fixture` compiles a real Rustls TCP/TLS client only for the explicitly
synthetic test-owned localhost server. `loopback-tests` additionally selects
`rcgen` for in-memory ephemeral test CA and leaf keys and the synthetic shared
plugin-contract fixtures. The normal fixture feature does not select rcgen.
There is no real AIGX endpoint, external HTTP or arbitrary URL API, host
credential access, production transport or actual user-facing activation.

## Existing approval route, bounded test-owned endpoint

1. A trusted synthetic host uses the actual existing signed-manifest-shaped
   plugin contract, exact manifest-bound offer, synthetic active pack and
   catalogue stamp, exact `ControlState`/grant readback and existing AIGX
   `Connector::open_review` + synthetic explicit `confirm`. The fixture only
   consumes the already-approved private `ApprovedRequest` through the
   optional connector's `SyntheticTransport`; it does not add authorization,
   mint a package receipt, grant, approval, native plan or native effect.
2. `synthetic_gateway` uses reserved synthetic opaque gateway/account/key
   references and mandatory nonzero account and key revisions with the fixed
   model alias `blueplanet-fixture-only`. The only allowed canonical DNS name
   is `aigx.fixture.invalid`, mapped locally and explicitly to the test-owned
   exact `127.0.0.1:<nonzero port>`. It is **not** actually resolved via DNS.
   Actual `ApprovedRequest` origin, port, complete vault binding (including
   both revisions), method/POST path, JSON type, body bounds, fixed model and
   exact reduced synthetic `ready/rule` fixture status must match. Different
   origin, account identity/revision, key reference/revision or nonloopback
   addresses fail before socket connect. There is no real credential/vault
   access, trust store discovery, resolver, environment proxy, URL
   concatenation, configurable arbitrary HTTP header, or redirect handling.
3. Connect once by the precise authorized socket address only, verify
   `peer_addr()` equals it and local address is loopback; no DNS fallback,
   alternate IP, proxy or automatic retry. The supplied bounded **test-only**
   CA DER is the entire root store. Rustls' standard WebPKI certificate
   chain and DNS SAN verification and explicit SNI `aigx.fixture.invalid`
   are used; no custom/dangerous verification bypass. Explicit TLS1.3,
   ALPN `http/1.1`, resumption disabled, no early data. Confirm actual TLS
   version/certificate/SNI handshake contract and recheck exact peer before
   constructing/sending any application bytes. Only then a fixed literal
   **fake** `Authorization` header is inserted into the synthetic request;
   never a real account key, model name or connection credential. Server
   fixture validates actual SNI, Host, path, fake header and finite body.
4. The validated HTTPS transport always returns `SyntheticFixture` with both
   production TLS/peer proof flags false. Locally observed handshake events
   are test diagnostics (not proof for any external connection). Reserved
   real `VerifiedHttps` construction and public production handoff stay
   disabled in the hardened connector; real local handshake success cannot
   manufacture that evidence or promote a native draft. Even with ModePlan
   permission, `into_native_draft` is unavailable for the fixture.

The public fixture constructor accepts only exact IPv4 loopback 127.0.0.1 and
its explicitly supplied test CA. No IPv6 or other aliases are claimed here.
Do not point it at an unrelated service on the local computer: the test
harness owns the ephemeral listener/certificate/port, controlled status and
fake account identity. The connector trait's ban on production outbound
transport still stands; this is an isolated actual *test* loopback TLS fixture.
The real network adapter must be a separately reviewed sealed implementation,
not another `SyntheticTransport` trait with self-attested booleans.

## HTTP framing, timeout, cleanup

- One connection per fixture object. A second even explicitly reviewed
  invocation cannot reconnect. Connect timeout is bounded by remaining
  monotonic review budget and a 100 ms fixture-only connect limit. Socket is
  nonblocking; handshake/read/write loops use the same private monotonic
  absolute deadline from the approved request (at most 10 s) and the shared
  cancellation flag; 2 ms bounded waits only while an actual call is pending,
  not an idle polling service. Check cancellation/deadline before first
  application bytes, throughout handshake/write/read, and prior to result.
  Partial write is never blindly retried as a new request; only continuation
  of the existing TLS frame is allowed. TCP closure on abandonment is local
  RAII. This fixture does not claim OS-level cancellation of arbitrary future
  blocking DNS/vault/system tasks. No timer or worker runs after return.
- Strict narrow HTTP/1.1 `200` JSON, response header <=8 KiB, explicitly
  canonical positive Content-Length <=32 KiB, exact body length, `Connection:
  close` and clean TLS close_notify required. Bounded incremental header scan
  and body accumulation, reject duplicates/ambiguous framing/extra trailing
  bytes, redirect/Location, Transfer-Encoding/chunking, Content-Encoding/
  compression, cookies, unknown headers, non-JSON/no length and truncated or
  unclean close. Intentionally not a general HTTP implementation. The
  existing connector separately checks strict finite ChatCompletion response
  and actual current before/after control readback, suppressing stale results.
- The only payload is a fixed synthetic model/request and finite `ready/rule`
  status fixture; no actual profile/owner/node/app data, traffic history,
  real credentials, user text or raw response leakage. `FixtureObservations`
  reports only finite booleans/counts/failure class for this local fixture;
  these are not trusted wire or production proof values. No logs contain raw
  headers, status, endpoint, model or body. Fixture RAM contains only the
  synthetic fake token and minimized test payload.

## Run the actual local fixture tests

The tests bind an actual private 127.0.0.1 ephemeral TCP server owned by each
fixture, generate ephemeral CA/server keys in memory, verify actual DNS SAN,
TLS handshake/read/write and close the listener/server. No real DNS or external
IP is contacted; no committed private key or actual account is used. A host
that does not permit loopback bind/connect fails the actual test, never falls
back to pretend transport. x86_64 Linux is the verified native target here;
other platforms require real independent feature tests.

```
cargo tree --locked --offline --no-default-features --edges normal
cargo test --locked --offline --no-default-features
cargo test --locked --offline --features loopback-tests
cargo test --release --locked --offline --features loopback-tests
cargo clippy --locked --offline --all-features --all-targets -- -D warnings
cargo fmt --all -- --check
```

Tested with Rust1.100.1 Linux x86_64, exact shared source blobs from main
`40f0da03bcb46e5c403ec87f614be6a6791efe21` (hardened AIGX connector and
plugin/native domain contracts). 9/9 tests in each Debug and Release: 2
strict HTTP framing tests + 7 actual loopback TLS and connector integration
cases, zero failures/ignored. Actual trusted CA + correct SAN/SNI/peer +
request/response success (fixture class only), wrong DNS/SAN or untrusted CA
before HTTP authorization bytes, exact vault/key/account revision mismatch and
wrong origin before connection, nonloopback refused, one connection/no replay,
redirect and invalid response framing/length/truncation rejected, cancellation
after actual fixture request and absolute response timeout. fmt/Clippy pass.
Default no-feature tests select no transport tests/dependencies; that is not
proof that real platform network support is already implemented.

## Dependency and footprint evidence

Pinned Rustls 0.23.49, ring 0.17.14, rustls-webpki 0.103.17,
rustls-pki-types 1.16.0 in actual lock; rcgen 0.14.10 selected only by explicit
`loopback-tests`. Rustls classical ring provider is deprecated upstream for
absence of post-quantum support; intentionally isolated to this classical
TLS1.3 fixture, not a basis to reduce real data-plane algorithms or declare
production TLS/Android parity. Use project-wide next-stage security/dependency
review before adopting any real host client. No cargo audit or CVE-free claim.
Official release references: [Rustls 0.23.49](https://github.com/rustls/rustls/releases/tag/v/0.23.49)
and [rcgen 0.14.10](https://github.com/rustls/rcgen/releases/tag/v0.14.10).

Actual locked Cargo license metadata: Rustls `Apache-2.0 OR ISC OR MIT`;
ring `Apache-2.0 AND ISC`; rustls-webpki `ISC`; rustls-pki-types
`MIT OR Apache-2.0`; rcgen `MIT OR Apache-2.0` (test-only); subtle BSD-3-Clause,
untrusted ISC, other observed native fixture transitive packages permissive
MIT/Apache-2.0/ISC/BSD/Unicode/Unlicense choices, existing local crates
GPL-3.0-only. Full test-feature Linux filtered metadata resolves 58 packages,
including test/build/proc-macro/local packages. This is actual dependency
license metadata, not a legal redistribution clearance or SBOM/vulnerability
review. Include original notices as applicable before shipping any optional
native artifact. No publication/redistribution is attempted here.

`examples/footprint.rs` is a no-execution illustration: explicit links to
fixture constructor/transport function pointers (not called), no socket or
network action. Actual same compiler x86_64 Release example bytes:

| configuration | raw ELF | stripped (`strip --strip-unneeded`) |
|---|---:|---:|
| default features | 437,744 | 332,432 |
| loopback-fixture (without test-only rcgen) | 2,296,864 | 1,817,104 |
| difference | 1,859,120 | 1,484,672 |

This measures the separately linked optional native fixture example, **not**
APK size, production client size, baseline proxy or runtime CPU/RSS. No base
product crate links this module, so this is not an instruction to change the
formal build or promise a package-size improvement. Linker/OS/architecture
and final actual production host features need separate measurement.

## Remaining real-host gate

An actual external AIGX connector is intentionally still unavailable. It
needs a reviewed sealed host-owned active adapter with real authorized DNS
resolution, resolved-address admission and actual peer binding against
private/link-local/metadata/rebinding risks, exact platform TLS/trust and
certificate policy, real credential vault lookup/revision and source
approval/disclosure UX, strict limits/stream handling including any approved
provider compatibility, independent cancellation and revocation fencing at
first byte, exact receipt and real native control-plan approval/CAS/verify.
No user network request, production key, external DNS or platform egress was
validated by this purely localhost candidate. Never enable arbitrary direct
network, WASI imports, proxy access or a real connector by setting flags.

## Additional pure destination-policy candidate

See [the separately reviewed production admission design](PRODUCTION-ADMISSION.md)
and opt-in `destination-policy`: exact public/private host policy, bounded DNS
result/alias/expiry, consumed numeric peer/actual peer and vault-revision
continuity shape. This adds no production transport proof, external request,
real DNS, actual platform vault/approval or default dependency. The real
VerifiedHttps class remains unavailable.
