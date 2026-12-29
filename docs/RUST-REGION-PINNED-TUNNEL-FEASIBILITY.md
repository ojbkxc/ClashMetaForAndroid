# Pinned Meow private region routing: offline core feasibility

Status: **test-only, production unsupported**. Meow source pin
`5ace53975cb654b8d26b7359bbe7390cb2c7ef61`, not an upgrade to its public
branch. The Kotlin private-region contract specifies requirements; it does not
certify an existing native capability. This follow-on fixture exercises the
actual pinned `meow-config`, `meow-tunnel`, `meow-proxy` and `meow-rules`
libraries without registering anything in the production app or core.

## Reproduction and safety

`tools/fixtures/rust-region-private/run_pinned_tunnel_private_probe.sh`
accepts the independently verified pinned checkout, existing offline
release/build archives and matching rustc. The original completed build
supplied those archives; checking a source commit alone does **not** attest
arbitrary prebuilt archives. The script rejects ambiguous archive matches and
dirty tracked source, compiles a standalone host test with panic=abort to
match the archives, and launches it only through the existing x86-64 Linux
seccomp deny-network wrapper. The wrapper verifies socket creation fails
with EPERM, closes inherited extra descriptors and refuses to execute if this
safeguard cannot be established. No Cargo downloads, listener, VPN/TUN,
daemon, root, real account/subscription, real address, HTTP controller,
external health probe or protocol dial are involved. The empty DNS client
list and disabled process lookup are additional fixture constraints.
The fixture's own TCP/UDP dial methods always return a fixture error,
including when its in-memory pick is a member; they cannot forward traffic.

The pin is the library under test. The adapter/CAS implementation and
synthetic time/evidence in this file are **not** part of that pin. The
16-thread race exercises a real Rust mutex and state update in a *test
fixture*, not a native production controller or remote transport handshake.

## What the real core proves

| Test | Observation |
|---|---|
| Config and actual `Tunnel::resolve_proxy` | A missing local target is skipped, so TCP and UDP reach the unchanged `MATCH,DIRECT`. An ordinary selector currently holding a non-UDP leaf matches TCP but the UDP target is skipped and reaches DIRECT. This is a correctness failure for a pinned region policy, not a valid automatic recovery. |
| Actual route priority and mode | With the test-only adapter inserted into the actual route table after baseline construction, the authored domain rule retains priority, unrelated names reach final MATCH, and both TCP/UDP matching of the synthetic service remain targeted at the fixture even when its pick is explicit Block. Its dial method rejects without contacting any leaf. The actual selected leaf *identity* can be checked against the original `Arc<dyn Proxy>` and is not a connection-success receipt. |
| GLOBAL and public namespace | Post-construction insertion leaves the original GLOBAL list, order/default and global-mode choice intact. Nevertheless the private name is in the real route table's public proxy map, and the actual listener forced-proxy path can reach it even in Global mode. Absence of ProxySelection does not eliminate that exposure. The current public rule-disable operation can also turn the supplement into a skip to final MATCH. |
| Provider and fallback | Real `ProviderSlot` replacement removes the selected approved fixture member and supplies an unapproved fixture member, which the real normal Selector picks; a static approved set cannot use that behavior. In-memory real Fallback with synthetically dead members still chooses its first leaf and recovers the earlier leaf over a currently healthy one. No actual delays or failures are measured. |
| Lifecycle and CAS | Explicit fixture Block keeps the matching rule targeted; a successful synthetic same-region confirmation can select the approved second leaf. A real retained route snapshot survives republish, so removal from the current map alone cannot fence an earlier private adapter. Retiring our fixture suppresses its old pick. Sixteen concurrent proposals expecting the same revision produce exactly one mutation and operation receipt in our private mutex; outside-members, old generation, expired, future/reversed evidence and newer contradictory samples fail. A replay and a retired lease fail. |

The following source anchors explain the negative results (all from the above
exact pin):

- [`meow-config/src/lib.rs:2727–2798,3747–3802`](https://github.com/meow-rs/meow-rs/blob/5ace53975cb654b8d26b7359bbe7390cb2c7ef61/crates/meow-config/src/lib.rs#L2727):
  automatic GLOBAL chooses ordinary declared groups/member names.
- [`meow-proxy/src/group/selector.rs:101–162`](https://github.com/meow-rs/meow-rs/blob/5ace53975cb654b8d26b7359bbe7390cb2c7ef61/crates/meow-proxy/src/group/selector.rs#L101):
  selected names are resolved against mutable slots; missing selection
  falls back to a first available entry.
- [`meow-tunnel/src/tunnel.rs:53–74,844–876,977–1018,1890–1936`](https://github.com/meow-rs/meow-rs/blob/5ace53975cb654b8d26b7359bbe7390cb2c7ef61/crates/meow-tunnel/src/tunnel.rs#L1890):
  current rules and public proxy map occupy one table; forced proxy
  resolves before mode; missing/ordinary UDP-incapable targets return
  `Missing`. This is actual matching behavior, not a UI bug.
- [`meow-api/src/routes.rs:969–1051,1124–1200`](https://github.com/meow-rs/meow-rs/blob/5ace53975cb654b8d26b7359bbe7390cb2c7ef61/crates/meow-api/src/routes.rs#L969):
  GET enumerates the map and named lookup checks it first. PUT checks
  ProxySelection but does not establish private namespace isolation;
  generic GET rules reveals rule targets and PATCH disable delegates to
  the same tunnel's rule switches.
- [`meow-tunnel/src/tunnel.rs:2181–2191,2308–2358,2407–2439,2600+`](https://github.com/meow-rs/meow-rs/blob/5ace53975cb654b8d26b7359bbe7390cb2c7ef61/crates/meow-tunnel/src/tunnel.rs#L2308):
  observer/registry publications and disabled-rule compilation are
  separate paths requiring consistent retirement and admission.
- [`meow-common/src/adapter_type.rs:5+`](https://github.com/meow-rs/meow-rs/blob/5ace53975cb654b8d26b7359bbe7390cb2c7ef61/crates/meow-common/src/adapter_type.rs#L5):
  closed enum does not define RegionStickyPrivateV1. The fixture uses
  the ordinary Selector tag only to exercise the match path; it is not
  the authenticated dedicated adapter from the Kotlin contract.

## Production implementation boundary

The evidence supports proceeding with a *native design*, not wiring this
fixture into Android/Rust builds. A new route-table private-target namespace
and trusted injected-rule identity would need to be committed atomically with
normal authored rules. Do not insert a private target into the shared public
`proxies` registry and rely on `hidden`, adapter naming conventions, or
`selection() == None`. The matcher must distinguish a trusted private rule
with an unavailable target from an ordinary missing rule: unavailable or
unsupported traffic for the former needs explicit rejection, not subsequent
MATCH. The public GLOBAL/selector, provider slots, named controller lookups
(including delay probes), listener forced overrides, arbitrary subscription
targets and dialer-proxy registry must not gain private edges. Existing
controller mutations/disable/reorder/rebuild paths must not accidentally
delete or bypass an active local policy; supported authored mutations retain
their existing meaning and precedence.

The independent lifecycle owner must fence the private state on rule/global mode
changes, configuration refresh, retirement, stop and network-generation
change. A stale route snapshot or TCP/UDP lease may otherwise retain an old
adapter; exact policy for existing flows versus new flows must be implemented
and tested separately, not inferred from this fixture. Native CAS and
same-instance authenticated readback need actual static fingerprints and
membership, runtime/owner/network epoch, expected revision/pick, exact
operation ID, actual monotonic application time and transport evidence. The
native producer must distinguish authenticated transport success/failure from
generic URL-test results, local cancellation, lazy first flight, target-site
failure and network change. Synthetic test observations must never be accepted
by a production path.

Required before enabling: production namespace + atomic install/retirement
under matching and controller mutation paths, native receipt and real
transport-attribution tests for supported HY2/VLESS/AnyTLS TCP/UDP as
applicable, restart/reload/network-change race tests, profile isolation,
no-regression authored/Global behavior, Android ARM64 build and true
device/network validation. Current Rust preview gate remains unchanged.
