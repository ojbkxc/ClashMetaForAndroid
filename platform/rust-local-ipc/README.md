# Private one-session read-only local IPC candidate

This crate is a minimal Linux-only host adapter for the existing Rust
`rust-control` typed ReadStatus contract, `rust-web-projection` serializer
and durable local host journal. It ships no executable, service manager,
daemon, HTTP/WebSocket, TCP, LAN/public listener, root helper, proxy data
plane, TUN or management API. No Write/Plan/Apply/Undo/Verify/launch or
arbitrary command entry point. Windows/macOS/Android transports require
separate implementations; other platforms expose no concrete transport.

## Trust and lifetime

The trusted local host owns a single current lifecycle, journal and
ControlState under its actual owner/control lock. It must provision a
fresh canonical private directory (0700), with trusted ancestors and a
dedicated local UID. It explicitly authorizes a single read grant using
`LocalReadGrant::from_host_authorized`. The existing Grant must contain
**only** StatusRead, exact owner epoch, no profile, and an unexpired
monotonic deadline. Request data cannot mint grants. The owner epoch is
a domain-separated hash of the actual claimed lifecycle boot ID, nonce
and serial; a prior owner visible in an **unclaimed** reopened journal
does not authorize publication. Use `monotonic_ms()` for the same
host monotonic clock when issuing a grant and constructing ControlState.

The operator host calls `ReadSession::bind` followed immediately by
`serve_one`; if not serving, drop the session. Binding never deletes an
existing pathname, including stale sockets. It creates only the fixed
AF_UNIX pathname `status.sock` in the verified directory and reduces its
mode to 0600 before accepting. The already-private directory prevents
other UIDs from accessing creation's short mode window. Verify current
directory and socket inode/UID/mode at admission and publication; drop
removes only the matching owned pathname, leaving uncertain/replaced
entries to explicit operator review. No auto-rebind or background accept
loop; expiration/revocation denies service, and the host must drop an
unused listener. The session is consumed after at most one accepted
connection, including denial, timeout or disconnect.

On connection the kernel's **SO_PEERCRED** verifies the actual connection
UID against the grant and server effective UID before parsing. Private
socket access alone is not authorization; root processes with another UID
are not granted status by this comparison. Same UID is the deliberate
local trust boundary, not app-signature or per-process authentication.
Connection-time peer credentials are not ongoing process identity or
protection against fd passing, same-UID compromise or a privileged root
attacker. There is no management authorization under any circumstances.
The host's Revocation handle is non-wire, permanently revokes that grant,
and linearizes with the nonblocking reply writes. Already transmitted
bytes cannot be recalled; truncated replies are not valid frames.

One absolute 1.5 second deadline starts at bind (not reset on slow bytes),
also bounded by grant expiry. Socket I/O is nonblocking with short waits
and revocation/deadline checks; no background worker or per-peer thread.
Local journal and filesystem calls remain trusted synchronous I/O. An
uninterruptible OS/filesystem call cannot be guaranteed cancellable; no
status is emitted after discovering an expired grant/deadline. Binding
denied by the host yields explicit TransportUnavailable, never an
alternate listener, TCP, shell or permission escalation.

## One-frame protocol

- Client sends 4-byte **big-endian u32** size, followed by precisely that
  many UTF-8 JSON bytes. Size must be 1..8192 (the existing control
  contract's MAX_REQUEST_BYTES).
- The only accepted existing v1 envelope is
  `{"version":1,"request":{"method":"read_status"}}`.
- Client **must** half-close its write end after the frame. A second frame,
  trailing socket byte, missing half-close, unknown/malformed method or
  any other typed request (Plan/Apply/Verify/Undo) is rejected. No error
  string, input reflection, grant or raw host detail goes to the client.
- A successful reply is the existing v1 **Web projection JSON** framed by
  the same size encoding (max 16384 bytes for this candidate). Client
  checks declared length exactly, bounded allocation, valid JSON/schema,
  and clears previous display on failure/disconnect or owner change. No
  persistent client identity, bearer token, arbitrary selector or write
  capability is sent. Server closes after one reply.

## Offline-only status semantics

The IPC obtains actual `ControlState::read_status`, two exact
`ReadScope::capture` calls, and `ProjectionSession::project_at`. It
does not construct a fake second ControlState in production. No profile
or runtime generation is exposed in this initial offline contract:
the control token must use exact claimed-owner epoch, absent profile,
generation zero and current journal transaction as state version.
Before/after journal snapshots, current lifecycle/intent, and typed
readbacks must agree. A changed, unclaimed, poisoned or mismatched
journal/owner is unavailable, not a stale projection. Recovery pending,
uncertain durable stop, or retained retired owners permit only Unknown.
Stopped plus clean requires exact current stopped lifecycle, durable
stopped intent, no retired owners/pending attempts, completed recovery
and no pending control write. Starting/validating/stopping/failed are
allowed only where the existing non-Ready lifecycle supports them; a
conservative Unknown is always valid. No connected-access proof, actual
proxy node, volume, traffic, plan, rule data or Ready is ever advertised.
A lifecycle Ready phase is rejected rather than downcast into a false
Stopped/Unknown result. Future real service needs separately verified
same-owner controller/TUN/readiness and fresh authorized projection;
this candidate is not that service.

## Verification

```
cargo test --manifest-path platform/rust-local-ipc/Cargo.toml --locked -- --nocapture
cargo clippy --manifest-path platform/rust-local-ipc/Cargo.toml --locked --all-targets --all-features -- -D warnings
# On a Linux runner permitting actual AF_UNIX pathname socket creation:
cargo test --manifest-path platform/rust-local-ipc/Cargo.toml --locked --features pathname-tests
```

Default tests exercise the **same private connected-session processor**
with real kernel Unix stream socketpairs. No public pair fallback is
provided. They verify kernel peer credential retrieval, exact one-frame
existing ReadStatus projection, no writes, stale/recovery/owner/grant
fences and journal corruption during input, bounded timeout/expiry,
revocation, malformed/oversized/trailing/multi-request denial. A specific
pathname capability check verifies either actual private bind/cleanup or
an explicit TransportUnavailable and no pathname created. The full
pathname-tests feature additionally tests real bind/accept, inode
replacement and peer interaction; this requires a host that permits
AF_UNIX socket() and must not be silently counted as passed just because
socketpair works. The current cloud sandbox denies AF_UNIX socket()
with EPERM even for local paths; it permits AF_UNIX socketpair.
The full pathname suite was compiled but could not be honestly executed
on that host. All tests use synthetic local lifecycle data and journals;
no real proxy, actual Ready engine, different-UID/privileged account,
shared service or network traffic was tested.

## Exact-source host broker composition candidate

LocalReadBroker is the next optional **in-process** composition of the
existing transport, not another server or policy authority. A trusted host
retains all four original authority objects at stable addresses under its
existing owner/effect lock: claimed HostJournal, Lifecycle,
OfflineSupervisor and actual ControlState. Construct the broker with
those sources and control. It does not create a ControlState, claim a
journal owner, replay/recover effects, repair storage, launch/stop a worker,
retire a slot, or persist any intent/attempt. Only the host's existing
authorized effect path may do those operations. Actual status reads may
perform the existing control contract's in-memory clock bookkeeping; no
configuration, operation, journal or proxy mutation is performed.

Object identity anchors are process-local wiring checks, not credentials
or distributed identifiers. A moved, replaced or differently borrowed
authority object cannot continue this broker. The durable claimed owner,
exact journal transaction, existing lifecycle and actual supervisor slot
remain authoritative; a trusted host must never create replacement
authorities with reused old owner IDs or instantiate competing brokers to
reset grant history. Addresses are not serialized, logged or used to grant
permissions. The read-only supervisor accessor observes its actual current
owner and current slot, including Pending/Observed/Stopping/Uncertain/
Settled; it does not alter supervision behavior.

After explicit local operator authorization, call authorize with an
existing **StatusRead-only** grant, the original sources/control and the
verified effective UID. The same actor/grant-epoch cannot be issued twice
within the broker's owner lease (up to 256 issued grants, then fail closed;
no eviction). A new authorized attempt revokes the older grant. Explicit
manager/owner/authorization changes should call revoke_active; dropping
the broker revokes the outstanding authorization. Durable grants, operator
authentication and globally unique epoch issuance remain the host's
responsibility; this bounded offline candidate is not an indefinitely
polling service or a replacement for a durable authorization registry.

A non-clone BrokerAuthorization captures full current source and
ReadStatus scope, expires within the original 1.5s deadline (which binding
does NOT extend), and creates no listener until explicit bind. The
bound BrokerSession consumes one connection via serve_one. Recheck
the exact original source objects, journal bytes/transaction/intent,
current lifecycle phase/manager/admission-blocked/unconfirmed-stop,
actual supervisor owner/ticket/child/settlement, and authoritative typed
ReadStatus across issue → bind → accept/read → projection/publication.
If the background worker changes its observation during the session, the
old frame is refused. Before each nonblocking frame write, recheck the
sources outside the revocation mutex; a snapshot cannot guarantee that
the underlying worker never changes immediately after an authorized write,
and already-sent bytes cannot be recalled. Incomplete responses must be
discarded. No generic transport callback or socketpair transport is public.

Positive non-Ready states have additional conservative checks: Validating
requires exactly its recorded validation attempt and no process slot;
Starting with a current worker requires a matching durable launch attempt
and exact observed child (an observed-but-not-recorded child is not yet
positive evidence); Stopping needs the matching launch and cancellation/
cleanup attempt and a non-uncertain slot; Stopped/Failed require no current
slot, plus the original projection fence's matching durable/lifecycle
evidence. Unknown remains possible, but mismatched positive state is
refused, never rewritten into a plausible status. A settled actual child
is not clean Stopped until the host retires it and records real settlement/
cleanup. No Ready, runtime profile, traffic, ranking data or management
permission is introduced.

The existing IPC CI workflow (all features) now also discovers the
broker's real-pathname composition test which uses **only** the synthetic
offline validator child. Test the real child identity, durable start/stop/
cleanup, Starting→Stopping→Stopped views, unchanged journal bytes and
transaction, superseded/reused/expired grant, manager event without durable
update, stale/unclaimed/other owner, wrong source object even when values
coincide, bounded grant history, and actual watchdog settlement mid-read
with no old frame. Local kernel-pair tests run in the current sandbox
without bypassing its pathname socket restriction. The pathname test is
compiled locally and must be executed on Linux CI before claiming that
the new broker composition's actual listener path passes. There is no
new service registration, actual proxy/TUN, root operation, TCP listener,
or production wiring in this candidate.

Candidate verification on Linux x86_64 with Rust 1.100.1: default IPC
suite 12/12 Debug and 12/12 Release (including five new broker tests),
host journal 8/8, offline supervisor 5/5. Formatting and both crates'
Clippy checks passed. All-features tests compiled, including the new
real-pathname broker test. The local sandbox still denies AF_UNIX
pathname socket creation; **this new pathname case was compiled only,
not executed locally**. Existing Linux IPC CI automatically runs all
features after review/integration; verify its actual pathname test
receipts before marking the composition's listener path complete.

## Exact one-shot local read client candidate

The optional client completes the **in-process** offline read-only path.
Only an already bound, trusted BrokerSession may mint LocalReadClient,
once, even if mint fails. No public pathname/UID/owner constructor,
Deserialize/Clone handle, discovery, reconnect or alternate transport.
The client handle may be moved to a trusted peer thread of the same
process; it rejects use from a different PID or UID. This is deliberately
**not** a separate-process authorization scheme. The actual server PID,
UID, verified private directory and socket device/inode, current exact
owner/state-version, non-Ready status/operation-pending flags, original
broker deadline and grant expiration are captured from the existing session,
not guessed by the client or supplied in a wire request.

Client verifies the actual canonical 0700 directory and 0600 socket
identity immediately before connecting, immediately after connecting and
before sending its fixed ReadStatus request. Kernel SO_PEERCRED must
match the exact captured server PID and UID. It uses a single nonblocking
AF_UNIX connect with CLOEXEC from descriptor creation. It may wait for
that one in-progress connect within the original deadline, but does not
retry connect, discover another socket, use a stale file or use TCP.
The client **never** creates a listener, deletes/renames/chmods a path,
opens a journal directly, calls lifecycle/management operations or writes
persistent state. A normal server closes and removes its endpoint after
delivering a one-shot reply; that expected post-reply absence is not an
error. Private same-UID trusted host assumptions still apply, and the
metadata/PID checks do not create protection against malicious same-UID
or root code. Future external CLI/desktop client authorization must
separately authenticate server identity, operator intent and grant
exchange; do not serialize or transfer this in-process capability.

The client writes only the existing typed v1 ReadStatus envelope,
length-prefixed, and half-closes its write end. Reads are nonblocking,
bounded by the same original absolute deadline and grant expiry. Accept
exactly one complete 1..16384 byte JSON response and EOF. Truncated,
oversized, malformed, trailing/multiple frames, timeout, denied endpoint
or stale token/state do **not** return a prior result. Revocation before
request is checked; the server independently gates every publication
write. Bytes already sent while authorized cannot be recalled; only a
complete result before the original expiry is accepted.

The independent pure decode_local_status contract returns LocalStatusView,
a display DTO, **not** deserialized ReadStatus, ControlState Observation,
Grant or effect/Ready proof. Strict serde schema requires exactly v1
offline Linux projection fields, explicitly null profile/mode, generation
zero, canonical decimal strings, exact expected owner and state version,
unknown access, empty read/write capabilities, a consistent stopped_clean
and write_pending, and a non-Ready state (the DTO has no Ready variant).
All unknown or optional runtime fields including traffic/ranking, node,
profile and diagnostic details are rejected even when null. Duplicate
fields, missing required keys, over-limit input or malformed JSON fail
closed. The actual minted client additionally compares the display state
and pending flag to its original exact reviewed broker scope. The pure
decoder does not authenticate data on its own; call it only after the
trusted transport/owner checks. No platform concrete transport is added
outside supported Linux hosts.

Tests use strict malformed/stale response fixtures, actual kernel Unix
socketpairs for fixed request/reply framing, half-close, EOF, timeout,
exact peer credential and same-token-state tests. The real all-features
Linux CI additionally uses the actual broker pathname socket with its
minted client over synthetic Starting→Stopping→clean Stopped receipts
and rejects a replaced inode before any connect, without touching the
foreign file. No real proxy/TUN, root change, external network, service
registration or production wiring is exercised. The local sandbox still
denies creating pathname AF_UNIX sockets, so the new actual pathname
tests are compiled locally only and must run on the supported Linux CI
before claiming complete path roundtrip verification.

Client candidate verification on actual Linux x86_64/Rust 1.100.1:
the default local suite passed 22/22 Debug and 22/22 Release (12 existing
plus 10 new pure decoder/kernel-pair client tests); format, default and
all-feature Clippy gates passed, and the all-feature suite compiled.
The sandbox explicitly denied local pathname socket creation; the two
new real pathname client cases are therefore **compiled only here**.
The existing Linux all-feature CI workflow must run their actual test
receipts in both Debug and Release on the integrated commit before
claiming concrete client pathname roundtrip success. No new dependencies
versions were selected; Serde/serde_json are existing pinned wire
libraries promoted for the portable pure decoder.


## One-shot local Web publication adapter

The same minted `LocalReadClient` can now consume its single authorized
session through `read_web_projection`. The trusted local host supplies a
synchronous presentation callback. It receives a borrowed
`LocalWebPublication` with the exact already-validated original Web JSON
and its redacted `LocalStatusView`. This is not a new serializer, schema,
transport, authority or alternate client constructor. The ordinary
`read_status` uses the same common verified exchange. Incomplete, malformed,
stale, other-owner, wrong-peer/endpoint or rejected responses never invoke
the presentation callback.

The broker's normal one-shot retirement after successful emission still
applies. This is a snapshot at authorized publication, not evidence of
a continuous connection, live grant, currently running engine or future
permission. The trusted host remains responsible for its existing owner
lock, current view/session identity, discarding outdated publications and
closing its WebUI projection fence on owner or authorization change. No
automatic polling/reconnect, file-writing, raw frame submission, HTTP,
WebSocket, browser IPC, separate-process trust, daemon or engine is added.
The borrowed JSON cannot be retained by reference after the callback;
copying an authorized snapshot does not extend its authority.

The new host fixture hands the exact bytes from a real kernel Unix
socketpair through the existing reply decoder to the actual WebUI
`ProjectionSessionFence` and static display model using local Node 24.24.0.
It checks an independently supplied expected owner/version, read-only
home-only status, rejects foreign/duplicate frames and closes the retired
fence. This socketpair test verifies framing/decoder integration only.
The `pathname-tests` feature adds the same actual broker/client → Web
model handoff, journal byte preservation, and rejected revoke/replaced
endpoint callbacks over a real private pathname; it requires an execution
environment permitting AF_UNIX bind. The same workflow requires actual
pathname tests in Debug and Release: no socketpair substitute or skip.
The Node process exists only in the test fixture, not the library/runtime,
and production static UI entry remains offline. No real Meow, traffic,
service registration or device is started.

## Host-owned offline observation adapter

The smallest missing host connection is an actual owning ControlState
observation producer, not another controller or a daemon mock. A trusted
local host with a held owner/effect lock may call
`HostReadSources::offline_observation` to initialize its *one* ControlState;
the adapter reads the real claimed journal, lifecycle phase/manager,
actual supervisor slot and exact pending command/child proofs, repeats the
capture, and emits only a non-Ready observation with the authoritative
owner and journal transaction as its state version. No arbitrary status,
profile, generation, configuration, network or process command is accepted.

For subsequent changes the host can call
`LocalReadBroker::refresh_offline_status` with its original stable source
objects, original mutable ControlState and independently authenticated,
unrevoked exact StatusRead-only host grant. The method uses the existing
ControlState observation/readback API, rechecks actual evidence, refuses
pending writes, avoids creating a control authority, never fabricates an
advanced state version, and revokes the prior one-shot publication grant
when advancing state. The returned status is host-internal; actual client
publication still requires the existing independent one-use broker
authorization, private peer-checked endpoint and final scope checks.
A real Ready runtime is unsupported by this offline adapter; mismatch,
unconfirmed cleanup, expired grant, and changed same-version state are
errors or conservative Unknown according to the existing evidence rules.

Synthetic tests use the actual host journal and isolated offline worker
and current Linux kernel socketpair publication: recorded validation,
process identity before/after journal confirmation, stopping with actual
worker exit before durable cleanup proof, clean stopped readback, recovery,
manager mismatch, unauthorized/wrong-owner objects, and stale same-version
status. No installed daemon, real engine traffic, system service, root
or public network is run. Existing feature-gated pathname tests are
preserved; where the local sandbox cannot bind AF_UNIX pathnames, compile
them and require the actual Linux CI gate to execute them.

Historical traffic is intentionally absent from this control scope.
Current v1 local IPC requires no active profile and exactly StatusRead;
neither that grant nor the ephemeral ActiveTrafficRankRead grant permits
disclosing durable application/site/node history. A future already-existing
store authority must supply its immutable, exact engine/profile/data
epoch/revision/calendar readAll result under a separately authenticated,
profile-specific history permission and real local selection. Linux has
no such production store/selection or actual daemon in this candidate.
Do not open another ledger, derive a profile from stale active data, reuse
Android storage as Linux authority, or publish fabricated empty history.

### One-shot local host entry and exit ownership

For a trusted host's explicit one-use status request,
`begin_owner_status_once` composes the exact UID/grant/replay gate with
the established observation refresh and existing broker authorization.
It never binds a socket on its own. The convenience
`open_owner_status_once` additionally binds the existing **private Unix
pathname** endpoint via its prior identity checks and deadline; there is
no TCP listener or general server loop. Both retain the original broker's
single owner and exact source/control objects. A host must authenticate and
revoke grants independently, hold its existing owner/effect lock during
these operations, and consume the session by one `serve_one` or drop it
when it abandons the request; the one-use client is minted only after
successful bind and is never transferable to another process.

The unique `LocalReadGrant` itself owns exact-grant retirement. It
travels by value from authorization to bound session. Dropping that
owner (including before bind, failed bind, canceled session, normal exit
or panic unwind) revokes its existing gate; external revocation handles
and minted clients are only observers/cancel handles. They cannot keep a
dropped grant alive. A retired/replayed grant cannot revive itself, and
dropping a superseded owner cannot retire a new unrelated grant. Bound
session teardown revokes first, closes its listener, and performs the
existing identity-checked cleanup; it never unlinks a foreign replacement
or a pre-existing path. Emission already completed during authorization is
not recallable and remains a one-shot snapshot, not continuing permission.

Tests exercise trusted entry rejection before observation, exact epoch
replay, abandoned and unwound grants, early/stale bind rejection and
unchanged foreign bytes, actual connected Unix socketpair publication, and
the feature-gated actual pathname entry→mint→serve/drop cleanup/replacement
scenario. No daemon registration, startup, system effects, traffic or
history authority is added. Actual pathname tests still require an
environment with Linux AF_UNIX socket support.

## Optional actual control-only fixture source

`control-fixture-status` is a deliberately separate native source variant
of the same local broker. It forwards the existing rust-host control-fixture
feature, but does not download or start a fixture, create a service, open
another endpoint, or change the default graph. The trusted owner explicitly
drives the existing fixed synthetic control fixture, including ordinary UID,
durable claim/intent, native configuration validation, exact child launch,
private authenticated Unix controller verification and eventual cleanup.
Only the actual native `ControlFixtureHost` can capture and recheck
`LiveControlObservation`; a raw ControlOnlyReceipt, externally supplied
state, synthetic OfflineSupervisor or incoming IPC request cannot be used.

After verified native control-only readback, under the actual owner/effect
lock, construct `ControlFixtureReadSources::capture` from the original
journal, lifecycle and mutable fixture host. The short-lived source exclusively
borrows the host and binds the native capture identity, same actual owner,
journal transaction/intent revision, native controller session and deadline.
Use the actual owner's one ControlState (only initialize a new authority
from `control_only_observation` once at trusted owner startup); construct its
one `LocalReadBroker::new_control_fixture`, then explicitly supply the
ordinary authenticated StatusRead grant via `begin_control_fixture_status_once`.
Bind and serve using `bind_control_fixture` and `serve_control_fixture`.
Never substitute a source or create a competing broker to reset the
authoritative owner/replay identity. A fresh capture of the same native session
cannot replace the captured identity of a prior authorization. Each native
capture may authorize at most one successfully issued broker grant, even if
abandoned or revoked; a new grant requires a new actual capture.

All grant checks, owner/source identities, bounded replay set, single-client
mint, endpoint/UID checks, deadlines, strict request, repeated native capture
fence before sending each chunk, projection and read client are the existing
broker/transport. Native monotonic deadline checks remain in rust-host; IPC
uses its own existing CLOCK_MONOTONIC grant clock, not an invented conversion.
This borrowed native scope deliberately provides **only Starting** during
the real verified AwaitingReady phase. The unchanged wire retains profile
null, generation zero, actual journal transaction version, mode null,
no read/control capabilities, unknown access and not stopped-clean.
No native IDs, controller details, paths, receipt, diagnostics or raw
evidence are serialized. The separate host-capability supplement does not
belong to this StatusRead-only wire. Retired/replaced/expired/unavailable
native evidence denies the publication; there is no fallback or Ready claim.
The owner explicitly revokes before dropping the source and performs native
cleanup via its existing lifecycle, not via this adapter.

Ordinary feature tests do not require the real native official asset.
On a non-root native Linux runner with actual AF_UNIX pathname sockets,
Node (existing Web model check), and the separately verified official
architecture-matched control-only fixture executable, run:

```sh
LXSEEK_TEST_MEOW_CONTROL_FIXTURE_PATH=/verified/absolute/native/fixture \
  cargo test --locked --offline --release --manifest-path platform/rust-local-ipc/Cargo.toml \
    --no-default-features --features control-fixture-status --lib \
    linux::broker::control_fixture::tests::actual_control_fixture_status_once \
    -- --ignored --exact --test-threads=1
```

The single explicit ignored test must actually be selected by that gate
(and must fail if prerequisites are unavailable). It uses the original
fixed, no-IP-network native fixture and exact real controller observation,
actual bound private endpoint, existing authenticated terminal/native
client, and ordinary existing Web JSON verified by the actual static model.
No public listener, browser authentication bridge, proxy traffic or runtime
readiness tests are implied. The historical ordinary IPC test suite should
continue to run unchanged in default and opt-in feature builds.

### Actual Chromium presentation check (manual AMD64 fixture only)

The same explicitly selected native control-only test has an optional
browser acceptance mode, `LXSEEK_TEST_CONTROL_BROWSER=1`. It starts a
controlled, ephemeral pinned Chromium session before the fixture child is
launched. The existing authenticated `LocalReadClient::read_web_projection`
callback forwards the original bounded redacted v1 bytes and independently
expected owner/version through a private, one-use test pipe. The browser
loads only allowlisted static WebUI assets from an ephemeral loopback
server. This server has **no host status or management endpoint**; it
does not authenticate browsers or expose controller secrets. Existing
production `main.mjs` remains offline, and the fixture is not deployable
production UI. No new native or Android dependency or public listener.

The actual browser test verifies the original shared projection fence and
home renderer, OFFLINE before delivery, Starting (not Ready) and unknown
access with no nodes, mode, traffic, write actions or animated Earth at
320/844/1280px, light/dark, and rejects foreign and repeated projections.
The read-only publication is labeled as a one-time, non-live control-only
snapshot. Explicit retirement clears it to OFFLINE before another native
capture; a single two-second browser-side fallback timer also closes the
snapshot. Both native pipe deadlines and child process group cleanup are
bounded; the final redacted marker is written exclusively after actual
Chromium DOM/retirement checks and child exit.

The manual `meow-control-fixture-check.yaml` AMD64 job provisions the same
pinned Playwright wheel hashes and Chromium version/revision as the
previous isolated browser gate, then runs the *same* named native IPC test
once, requiring the independent marker as well as its original actual
native test/readback/cleanup receipt. ARM64 still performs the original
native IPC test and explicitly records browser untested, not passed.
Browser-only synthetic-shape smoke tests cannot create that CI receipt
or substitute for actual authenticated native IPC. There is no general
browser transport, live VPN/data-plane proof, production startup or release.

## Opt-in one-shot loopback HTTP status gateway (`local-web-status`)

Feature `local-web-status` (off by default, zero new crate dependencies) adds
an optional one-shot IPv4 loopback (`127.0.0.1:0`) HTTP read-only adapter
(`BrokerAuthorization::bind_web_status` -> `LocalWebStatusGateway::serve_one`,
plus `bind_control_fixture_web_status` / `serve_control_fixture` when
`control-fixture-status` is also enabled). It reuses the exact same
`BrokerScope` double-read fence, shared `build_status_projection` v1 serializer,
`decode_local_status` double-check, original authorization deadline, and
automatic `LocalReadGrant` retirement on completion, failure, or drop.

- No default listener, caller-supplied bind address, accept loop, retry, CORS,
  cookies, or write/management endpoints.
- Accepts at most two IPv4 loopback connections: an optional neutral static
  `GET /` (credentials forbidden) and one authenticated `POST /v1/status` with
  `Content-Length: 0`, strict `Host`/`Origin`/`Referer`/`Sec-Fetch-*` checks,
  header allowlist, zero pipelined surplus bytes, and opaque one-use
  `NativeWebStatusHandoff` headers (`authorization: Lxseek-Status <64-hex>`,
  `x-lxseek-csrf`, `x-lxseek-owner`, `x-lxseek-version`, `x-lxseek-epoch`,
  CSPRNG nonces via `libc::getrandom`).
- Same-origin browser access alone is not authorization; no production launcher
  or live `Ready` engine claim is added.
- Explicit verification: `control_fixture::tests::actual_control_fixture_web_status_once`
  (gated on `control-fixture-status,local-web-status`) exercises the real
  official Meow v0.34.1 binary on native AMD64 (`52937685792`, `342d3c1`) and
  ARM64 (`52936453944`, `d4077d4`); opt-in example
  `examples/local_web_status_browser_fixture.{rs,py}` warms isolated Chromium
  151.0.7922.34 before binding the gateway, validates `GET /`, authenticated
  `POST /v1/status`, replay refusal, and Node `StatusLocalHostPort` +
  `model.mjs` (`OFFLINE -> 已停止 -> replay rejected -> retired`). ARM64
  browser remains explicitly untested.
