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
