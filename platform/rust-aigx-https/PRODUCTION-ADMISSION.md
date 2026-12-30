# Future approved AIGX real-host admission (pure geometry, not transport)

The optional `destination-policy` feature provides a bounded reusable pure
precondition check for a later trusted real host. It has **no** DNS resolution,
socket, TLS, vault, browser, OS settings, credential bytes or network calls.
It does not start a production service, authorize any guest or create a
`VerifiedHttps` proof. Default features remain empty. This feature alone
selects only existing optional domain crates and their existing JSON deps; no
Rustls/ring/rcgen/TLS library. The separate `loopback-fixture` continues to
execute only controlled synthetic localhost TLS, never real AIGX. No policy
authority/store is added: all host shapes must originate from the existing
trusted authorities and their current readback.

## Destination class and user approval

- `DestinationPolicy::public_default` is the ordinary default. Accept only a
  canonical HTTPS DNS origin from existing `GatewayProfile` (exact configured
  port, fixed POST path/model and current opaque account/credential revisions).
  Use a conservative public-address **candidate** classifier, not a claim an
  address is globally routable or safe: deny IPv4 special-use prefixes,
  RFC1918, carrier-shared address space, local/metadata, multicast/reserved,
  documentation/benchmarking and special globally reachable anycast; IPv6
  only 2000::/3 excluding IETF-assignment, transition, documentation and
  special service prefixes. Reject IPv4-mapped/compatible IPv6, NAT64,
  6to4, loopback, unspecified, link-local, multicast and private addressing.
  Known cloud platform service addresses (including AWS IPv6 IMDS and the
  Azure virtual platform IP) are specifically denied. This is conservative,
  not exhaustive of future/provider-specific addresses or local routing. The
  actual platform policy must additionally supply its current complete deny
  CIDRs and revision; >32/invalid prefixes fail rather than silently truncate.
- A separate optional self-hosted mode accepts only exact reviewed RFC1918
  or locally assigned FD/8 ULA **address pins** (1..8), never a general private
  subnet grant. Never loopback, link-local, metadata, special/shared ranges or
  public addresses in this class. `PrivateReviewShape` binds the entire
  gateway/vault profile, complete platform deny snapshot, policy revision,
  distinct local private-review reference, exact pins and expiry. Producing a
  `PrivateReviewShape` is validation, not confirmation; actual UI/permission
  authority must explicitly review the private exception with the operator.
  The existing gateway DNS syntax still excludes `.local/.internal` and IP
  literals: ordinary DNS names may resolve to explicitly reviewed self-hosted
  addresses. Additional reserved DNS names (.invalid, .test, .example, .onion,
  .arpa and reserved example domains) cannot be a production policy or alias.
  No global allow-private setting, trust-all certificates or auto fallback.
- Exact `ConfirmedDisclosureShape` carries separate existing review **and**
  confirmed-approval references, original entire policy and expiry. Supply it
  only from the actual hardened connector after independently authenticated
  user approval; shape alone is not a permission, cannot mint a grant or
  authorize a send. The future review UI must show exact destination/method,
  model, chosen account label, minimized outbound data and cost/external
  transfer risk; for private addresses show the exact reviewed pins,
  dedicated private exception/risk and scoped trust. No actual UI or user key
  is accessed in this crate. A missing, changed or revoked approval is not
  replaceable with any untrusted value or a previously approved plugin.

## Exact DNS, numeric socket and peer binding

1. Future host resolver obtains the complete A/AAAA set for the **approved
   original hostname** and observed alias chain. No guest resolver parameters,
   search-domain tricks, discovery of alternate schemes or hosts, redirects,
   arbitrary DNS override or environment proxy. Resolver performs actual
   platform/trust verification and records its unique epoch, exact queried
   hostname/port, ordered aliases (<=8 canonical permitted names, no
   loops/duplicates), **all** addresses (1..8, exact port, no duplicate,
   no IPv6 scope/flow override), monotonic completion time and minimum actual
   TTL over chain and all answers. The pure `ResolvedObservation` clamps
   freshness to <=30s, rejects zero TTL/overflow, and doesn't prove DNS was
   queried or authenticated. A truncated/unsafe/mixed result fails entire
   set (not just selecting a good IP). Any newer DNS epoch/changed address or
   alias chain, TTL, gateway, policy/deny state or disclosure invalidates the
   previously admitted plan.
2. `prepare_peer_plan` checks all results against exact policy, freshness,
   exact confirmed review shape and <=120s maximum review window. A private
   set must be entirely included in the exact private pins. `choose_once`
   consumes this plan and admits only one exact numeric candidate; real
   transport must connect to this exact `SocketAddr`, never re-resolve a
   hostname or attempt another address. This is geometry, not a connection
   or permission. The original hostname remains the certificate SNI/Host
   identity; aliases or IPs do not replace it. No auto retry. A new actual
   lookup/TTL expiry requires a new appropriate exact user-authorized
   host transaction, not silent refresh under an older consumed attempt.
3. Establish actual TLS with normal certificate chain + original hostname
   verification and exact observed connected socket peer, within deadline
   and still-current egress/network policy. Peer route may be local/overlay
   even if the IP appears public, so actual platform egress must prove
   authorization; no automatic proxy/env fallback or DNS re-resolution.
   Existing special-range table does not prove the OS route or detect every
   provider metadata service. For legitimate private gateways use normal
   verified hostname/certificate; any private CA requires a separate exact
   operator-reviewed, origin-bound trust record/revision, never global root
   injection or acceptance of invalid certificate/name/expiry/chain.
4. Immediately before actual secret retrieval/send, `consume_peer_continuity`
   consumes the selected attempt and rechecks **actual socket peer** exact
   IP/port, actual current resolver observation, entire gateway/account/key
   and policy/deny snapshot, same confirmed review/approval/expiry, and
   actual current vault binding. It refuses even a different previously
   allowed DNS result, IPv4-mapped alias, altered policy with unchanged
   revision, stale/mixed/cached/rebound resolver answer, clock/TTL expiry,
   changed approval or rotation (same identity but changed account/key
   revision). A success is `PeerContinuity`, a private geometric check only,
   not TLS evidence, approval, credential lease or proof of actual outbound
   connection. Method inputs are trusted host readback shapes; malicious or
   faulty hosts could fabricate them. Do not convert untrusted wire/guest
   claims into these types. Compile-fail tests enforce consumption on both
   choose and continuity paths; existing hardened connector remains sole
   one-review/one-attempt authority, never reset it by preparing another
   geometric plan for a consumed approval.

Address classification uses a conservative subset derived from the official
[IANA IPv4 special-purpose registry](https://www.iana.org/assignments/iana-ipv4-special-registry/)
(updated 2026-12-08), [IANA IPv6 special-purpose registry](https://www.iana.org/assignments/iana-ipv6-special-registry/)
(updated 2025-10-09), [AWS EC2 metadata documentation](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/instancedata-data-retrieval.html)
and [Azure virtual platform IP description](https://learn.microsoft.com/azure/virtual-network/what-is-ip-address-168-63-129-16).
This table is deliberately not IANA routability, a global blocklist or proof
about a particular network. The actual OS/host policy must deny its own
local/shadow-routed/metadata/control service addresses and fail closed if
that authority is unavailable. No geolocation-based routing or access rules.

## Actual real HTTPS proof and platform vault handoff (not implemented)

The later real implementation must live inside an independently reviewed
**sealed native transport**. Its private proof may only be minted from the
actual connected socket + verified TLS connection with correct cert/SNI,
current trusted gateway/origin/model/path/trust revision, `PeerContinuity`,
actual platform route policy and live authenticated review/pack/catalogue/
activation/native status and grant, under the real host-owned admission lock.
No publicly settable `tls_verified` boolean or renewable guest permission,
callback from test/injected code or certificate buffer presented on the wire
can be converted into this proof. Keep the current `VerifiedHttps` class
constructor unavailable until that **actual** host operation exists, with
end-to-end TLS/peer/identity/expiry/revocation tests. Cancellation and
absolute deadline are checked at actual DNS/connect/TLS/vault/stream/first
byte boundaries, with bounded decompressed data and independent cleanup. Use
only exact fixed POST `/v1/chat/completions`, reviewed model, minimal approved
status and matching response schema; do not allow raw HTTP tool/redirects,
arbitrary target changes or credentials to cross WASM/model boundary. A
future real adapter can determine whether standard HTTP chunked/other
provider metadata is supported under explicit streaming caps, not pretend
current fixture grammar is complete gateway compatibility.

Production credential retrieval requires the actual reviewed platform vault
binding and an exact, fresh account/key revision readback, with unlock/consent
where required. Example intended platform adapters: Android Keystore-backed
app-private credential store, Windows Credential Manager/DPAPI, macOS
Keychain, or Linux approved secret service/headless provisioned protected
secret store; actual APIs/lifecycle and least-privilege tests separate. No
platform keychain/vault access, authorized real credential, real DNS/egress
policy, user-confirmation UI or production TLS in this candidate; **Unavailable**
is the correct production state. No plaintext config/env/guest secrets
fallback. Root/Magisk or service environments do not gain broader access.
Credential values exist only in the trusted transport at the last necessary
boundary, never in guest memory, responses, error or audit records. A real
external call requires explicit user consent and matching account/key source;
any future returned advice follows the existing separate single-use sealed
native draft gate and actual `ControlState::plan` + human native approval +
CAS/verified effect. This geometry result alone can never trigger anything.

## Verification

Native Linux x86_64 Rust1.100.1 against exact main `8a680ad5d680a3a1a086fe4f11e09bf4d2ef600e`
loopback fixture preimage and shared hardened AIGX/native sources. All actual
policy cases use synthetic `IpAddr`, `SocketAddr`, host-origin shapes and
monotonic counters; **no real DNS query, connection or vault lookup** in these
policy tests. Combined features retain the already isolated true loopback
TLS fixture:

```
cargo test --locked --offline --features destination-policy
cargo test --release --locked --offline --features destination-policy
cargo test --locked --offline --all-features
cargo test --release --locked --offline --all-features
cargo clippy --locked --offline --all-features --all-targets -- -D warnings
cargo fmt --all -- --check
```

Pure policy: 6 behavior cases and 2 compile-fail single-consumption cases,
including reserved IPv4/IPv6 addresses, AWS/Azure service denials, private
pins vs public/mixed DNS, bounded aliases/TTL/port/scopes, actual platform deny
shape changed even same revision, exact one numeric peer and resolver epoch,
approval replacement/expiry, account/key revision rotation. All-features
Debug/Release: each 15/15 behavioral tests (6 pure policy + 2 framing + 7
actual loopback TLS fixture) and 2/2 compile-fail; fmt/Clippy pass. Default
features remain zero selected dependencies and `destination-policy` has no
TLS dependency; no APK/engine/runtime linkage or production network proof.
