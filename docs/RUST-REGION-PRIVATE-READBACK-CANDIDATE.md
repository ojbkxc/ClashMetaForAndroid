# Rust same-region sticky route: native-private prerequisite (candidate only)

## Scope / version

The existing Rust (Meow) purpose wiring gate remains **false**. This proposal
adds a pure Kotlin receipt/transaction contract, not a native selector, FFI
entry, configuration compiler extension, API endpoint, saved rule, or product
feature. It has no network actions, no Root, and no change to either APK's
effective routes. The Go data-plane implementation is separate.

Audited CMFA base: `aa17995b5fa68a3d053c3cda639af14b08fd70a9` and the
staged `RegionRouteTarget.kt` candidate from the separate shared-model lane.
At the time of the audit, remote main `8c3e00a5c71e5b0abcfd5d87c333ae0717ae36ec`
included the subsequent CLI-workflow change; this candidate does not write
that workflow or the shared model. Merge this Kotlin candidate only together
with the reviewed shared model prerequisite. The adapter lock pins
[meow-android e182554](https://github.com/meow-rs/meow-android/tree/e182554db37682b81204f56c4960fec6e677ef6e)
and [meow-rs 5ace539 v0.34.1](https://github.com/meow-rs/meow-rs/tree/5ace53975cb654b8d26b7359bbe7390cb2c7ef61);
do not assume a later upstream version behaves identically.

## Why the ordinary selectors are insufficient

| Actual source in the pinned Meow tree | Consequence |
| --- | --- |
| `crates/meow-config/src/lib.rs:2727–2798,3747–3802` | The synthesized GLOBAL gathers registry members, including hidden normal selectors. The primary default is MATCH's usable target, first usable declared group or first usable leaf. Adding a hidden category can change GLOBAL membership **and default**. |
| `crates/meow-proxy/src/group/selector.rs:99–162,212–230,292–331` | Public selection mutates by name. Missing/unset selection resolves first static/provider member; clearing a manual selector is a no-op. The selector has no explicit BLOCK choice. Existing UDP leases may still carry a previously committed flow. |
| `crates/meow-proxy/src/group/fallback.rs:177–220,290–352,427–448` | Picks first alive, rotates dials even when every member is marked dead, automatically returns to recovered preferred member. This is not sticky/no-failback and not explicit all-failed BLOCK. |
| `crates/meow-api/src/routes.rs:1028–1051` | Public PUT calls `selection.set` on a route snapshot. It has no expected old choice/version, no private-write fence. A hidden display property is not an access control. |
| `crates/meow-proxy/src/health.rs:158–187`, `crates/meow-api/src/routes/delay.rs:66–99` | URL probes record zero/dead for any failure; the public delay API maps to 503/504, not a transport-phase receipt. HTTP target/DNS/timeout/cancellation cannot establish failure of the remote proxy transport alone. |
| `crates/meow-proxy/src/group/mod.rs:176–265,1072–1113`, `crates/meow-proxy/src/vless_adapter.rs:377–399` | Existing automatic-group heuristics exempt certain resource/capability failures but count a group streak and string-matched refusal, and count elapsed dial deadline on drop. VLESS can defer its request to first write. Neither that tracker nor successful allocation/dial-return establishes same-leaf authenticated remote transport evidence. |
| `crates/meow-tunnel/src/tunnel.rs:1005–1034` | Global mode explicitly selects GLOBAL; Rule mode evaluates the original rule table. A leak into GLOBAL is an actual change in routing behavior. |

CMFA's `RustControl.kt:227–237` performs the current public name-based
GET→PUT→GET and tests the returned selection; it is not an atomic compare
and swap. Its six-worker website test `checkGroup:282–333` consumes a generic
delay/HTTP result, intentionally not a protocol/transport failure proof.
Do not reuse either for private region selection/health.

The existing strict source checker, `core/src/main/golang/native/config/rust_preview.go`,
does not admit arbitrary hidden, rule-provider or custom adapter declarations.
`rust_local_policy.go:41–170` calculates canonical *source-static*
fingerprints over typed YAML (sequence order/scalar tags/credentials included)
and actual flat manual selectors. A source-stable fingerprint requires the
exact staged bytes to be bound to the native load receipt; public Meow
`/proxies` name/type/membership alone cannot prove authentication/credential
identity. `rust_local_policy.go:219–229` preserves authored rules before
the existing supplement and final MATCH. Changes to these semantics are out of
scope here. `Clash.kt:31–32,63–100` and `RustEngineRuntime` retain the
existing preview safety and exact staged config/mode/runtime checks.

### Executed offline counterexample (actual pinned host parser)

`tools/fixtures/rust-region-private/pinned_meow_selector_probe.rs` links the
pinned Meow host `meow-config` and Tokio already built from the locked source.
It constructs only synthetic static SOCKS5 declarations using numeric
loopback placeholders, a MATCH,DIRECT rule, and one hidden manual selector.
It creates no listeners, providers, tunnel or real proxy traffic. For the
observed run, the supplied Linux x86-64 unprivileged **deny-network fixture
wrapper** first installed an inherited seccomp filter rejecting socket
creation, connection, bind/listen/accept, sends and io_uring setup, checked a
socket attempt returned EPERM, closed inherited extra descriptors, and failed
closed if enforcing that restriction was unavailable. The fixture then used
Meow's genuine in-memory `load_config_from_str` and native selector objects.

Observed PASS:

* Original synthesized GLOBAL current = first real fixture leaf.
* Adding a hidden normal selector changed GLOBAL's membership and current
  default to that hidden selector.
* Hidden selector still exposes manual selection; `force_set(None)` did not
  clear the current choice.
* Explicitly synthetic zero health bits on both approved fixture leaves still
  left a selected member; no strict blocked state.
* Genuine in-memory `FallbackGroup::new` returned a member when both
  synthetic health bits were dead. Recovering its second member selected it,
  then recovering the first member preempted the still-healthy second. No
  probes/dials were invoked.

This is a real host **configuration graph/selector counterexample**, not a
real network diagnosis, native Android TUN proof or approved adapter feature.
The existing cached release rlibs were used, not a new complete engine rebuild.
The fixture/wrapper are standalone developer test material, never installed,
never called automatically, never part of Android packaging. To replicate,
compile the original pinned engine host test/library from its locked inputs
and link the Rust fixture against the corresponding `meow_config`, `meow_common`, `meow_proxy`, Tokio rlibs
and native link search paths. Build the C safety wrapper on qualified Linux
x86-64, and run the fixture only through the enforcing wrapper; if unavailable,
do not substitute a network-enabled test.

## New pure contract

`RustRegionPrivateContract.kt` recomputes the shared RegionMembership from a
trusted source snapshot and user approval. It requires:

* Rust scope, approval identity, exact origin flat manual/provider-free group,
  unique approved region labels and exact source-static leaf identities.
  Labels do not prove physical exit geography. Stable subscription identity,
  current source-config SHA-256, prepared-runtime SHA-256 and network/runtime
  generations are distinct. Rotated credentials, changed identity or unknown
  labels cannot authorize a new leaf. Empty retained candidates require
  explicit BLOCK, not fallback through MATCH/other regions.
* Complete baseline *public* native graph and original authored rule order
  captured before composition. The private name is internal and collision
  checked; no imported private group or provider. Post-load readback must
  retain the exact public graph, GLOBAL's member order/default, nonprivate
  current choices inside their original member lists, and expected rules
  with the exact trusted supplement inserted before unchanged final MATCH.
  A private adapter must be an actual dedicated adapter with explicit block,
  no ordinary public selection mutation, exact approved members and
  independently verified staged-identity/atomic-CAS/transport capabilities.
  Today none of this capability handshake exists in the pinned FFI; do
  not construct those facts from the public API response or Kotlin constants.
* Native-attributed transport evidence only, generation/leaf/member-sequence
  bound and at most 15 seconds old. Generic URL test/history, inconclusive
  evidence, stale network or other region never establishes failure. The
  shared sticky state may initially choose an approved but untested member
  (selection pending verification, not a healthy assertion). After actual
  current-member failure, it may choose only another retained member whose
  attributed transport success remains within the 15-second window; if none
  exists it proposes explicit BLOCK. Inconclusive events never renew an old
  confirmation or reopen a blocked route. Observation times are producer
  monotonic samples, not the delivery time; future, reversed or expired
  timestamps and obsolete sequences cannot change the selection. A future native producer must establish the actual protocol
  transport phase/cause and actual picked static leaf even on asynchronous
  TCP/UDP, distinguish local cancellation, network epoch changes, target
  failure and unsupported transport, and never treat lazy-connect/first
  flight as authenticated remote success.
* Generate a private CAS proposal only when sticky selection really changes.
  A fresh full verified readback under the trusted owner/route lock allows
  one local admission, only within the monotonic deadline of both the
  triggering observation and any positive target confirmation. A proposal
  expiring before admission is dropped, without mutation; old samples cannot
  be replayed. Actual native adapter must compare exact owner/membership/
  runtime/revision/old choice, evidence sequence and deadline under the same
  monotonic clock, reject newer contradictory evidence and mutate atomically
  (no public PUT), then return an operation-correlated settlement and exact after-readback (the
  native mutation request ID must match the issued operation, not just the
  resulting choice/version; its real monotonic application timestamp must
  be within the admission/deadline interval). A new guard is accepted only on a freshly
  initialized private adapter, revision one with no previous mutation; host
  owns one guard per never-reused runtime revision.
  Pending or retired state never publishes guessed current selection.
  Timeout/unknown does not retry; only definitive no-late-write settlement
  with exact unchanged readback may release a failed proposal. Any conflict
  retires the scope; fresh verified runtime/recovery is then required.
  BLOCK when no proven fresh healthy alternative remains is explicit
  (not null/missing), and only fresh same-region transport success may select
  a retained member again. Ordinary user selection
  and public GLOBAL remain outside this private mutation path.

The candidate outputs no actual program command and cannot prove its own
native flags/receipts. It does not implement app identity checks or substitute
for the existing exact Android UID/profile/permission guard. No product
feature-capability flag changes.

## Lowest-risk native follow-up (not implemented)

1. Review a pinned, private adapter design inside Meow core that is excluded
   from all public/default/GLOBAL/selector/provider surfaces, never registered
   from untrusted YAML, and has an explicit native block representation.
   Native resources must be session-scoped; do not reuse the normal selector
   store just because a generated name matches. Ensure existing flow and UDP
   lease semantics remain explicit (no silent relabel or forced reconnect).
2. Add an isolated typed native receipt/effect interface for the exact
   staged static source and runtime. Verify the *unmodified* baseline
   public graph and rule ordering before composing, prove private-only
   rule supplements, verify before attach and after attach under the same
   runtime owner/profile. An inability to build or verify it is explicitly
   unavailable, not a hidden fallback to public GLOBAL, DIRECT, or another
   region.
3. Independently prove native TCP/UDP transport attribution using only
   authorized synthetic fixtures; handle concurrency/retired generations
   and delayed acknowledgements. Require a complete, authenticated atomic
   CAS/settlement path and independently verified blocked behavior. An
   existing URL-test or Meow alive bit is insufficient. Keep preview gate
   false throughout candidate testing.
4. Future Android ARM64 integration and authorized device tests are separate
   release criteria. Test 20/500/4096 nodes, profile refresh with credential
   changes, region label ambiguity, hidden-name collisions, nested groups,
   ordinary public selection, same-network confirmed failure, network change,
   all-failed block, recovery, stop/reload/rapid mutation, private/public
   isolation and simultaneous Go/Rust builds. No real network/Android/root
   behavior is claimed by this P0.

### Local tests

- Pure Kotlin/JVM tests: current shared RegionRouteTarget candidate +
  RustRegionPrivateContract, synthetic graph/evidence/settlement only. Ten
  tests passed (including exact source digest and no-retained-candidate block).
- Existing Go static-source tests using the pinned local dependency cache,
  Go 1.26 with `cmfa no_easytier no_naive no_zerotier` tags and offline modules:
  seven selected config tests passed, covering canonical mapping, credentials,
  source CAS, original-rule order, unsupported authored policy, and partial
  revalidation. Initial all-optional-protocol run was unavailable because
  three optional modules were uncached; no network retrieval was performed.
- Actual pinned host graph fixture: PASS with deny-network wrapper, as
  described above. Not an Android/ARM64 build or actual node availability test.

No new FFI capability, package/version/signing, native core export, APK
or production gate is changed in this candidate.
