# Optional private Linux plugin inventory IPC

This is a new opt-in library, not a listener/daemon, executable, transport
for plugin operations, production Web API, Android feature or runtime host.
It depends on the actual rust-plugin-manager and its separately reviewed
presentation module (bridge patch d3489b331c2455a2a9e25f191f8d56b115c0aac62b118ad3304c643460a0cb20).
These existing crates and CLI are not modified. Other OSes expose only
linux_transport_supported=false, not a fallback socket.

## Host trust and one-shot lifetime

After explicit local operator read authorization, the trusted native host
constructs ReadGrant::from_host_authorized using its actual, nonserializable
LocalOwner and verified expected UID; no client-supplied owner/grant is
admitted. Real/effective UID must match and be non-root. LocalOwner itself is
authenticated by the real manager on inventory read. The native host issues
a separate 128-bit CSPRNG nonce and retains a host-only Revocation handle.
The move-only grant carries one exact owner/session and one absolute 1.5s
deadline from authorization, not bind. The descriptor/request frame may be
handed to an independently authenticated local native client; never put
it in URLs, browser storage, logs or a serialized management credential.

Explicit ReadSession::bind(root, grant) requires a trusted canonical absolute
0700 directory, actual effective owner, no symlink parent ancestry, trusted
root-or-current-UID ancestors (shared writable only when sticky). Opens the
directory with O_DIRECTORY/O_NOFOLLOW and retains its identity. The fixed
pathname plugins-read.sock rejects any preexisting file, socket, dangling
symlink or uncertain identity; no unlink-before-bind, no stale cleanup by
guessing. Bind reduces own socket inode to mode 0600, confirms directory and
socket owner/type/device/inode/nlink/mode before accept and each output phase.
Drop revokes authorization, closes listener, and unlinks only its exact
owned socket pathname if still verified. No default bind, abstract socket,
alternate path, automatic rebind, daemon, background task or peer loop.
An unserved or failed grant is consumed/retired.

SO_PEERCRED checks the kernel-reported peer UID before reading a frame.
This is same-UID local trust, not app-signature or process authentication.
Does not defend hostile code under the same UID, fd passing or privileged
root attacker. Directory/check/unlink logic does not purport to be atomic
against hostile same-UID replacement races. Root credential mismatches are
not approved. The optional native client below also verifies server UID/PID, fixed
directory/socket identity, lifetime and strict projection. Same UID and
PID are not a replacement for native channel/operator authentication.

## Protocol and source

Client sends exactly a big-endian u32 size (1..1024) followed by UTF-8 JSON:

    {"version":1,"method":"read_plugin_inventory","owner":"<scope>","session":"<scope>","nonce":"<one-shot>"}

Fields/duplicates/unknown methods, wrong owner/session/nonce, lengths,
trailing bytes, multiple requests and absent write-half-close are rejected
before any source read. Request must end with write half-close/EOF. No
arbitrary paths, selectors, commands, install/update/remove/enable, native
review/approval or execution methods. Each accepted connection consumes the
entire session regardless of success; obsolete nonce fails every fresh grant.

The only public serving path accepts local socket, authenticates it, and
reads actual authenticated LocalPresentation::read on the supplied read-only
instance. No duplicate catalogue/manager authority, no new proposal or
activation. Projection is rechecked at publication: exact schema/scope,
view and durable inventory stamp, read_only capability only; finite signed
manifest metadata, rows <=128, management_only true, activation null and
empty actions; extra fields, missing explicit nullable metadata and any
manage/worker/raw source projection are rejected rather than redacted.
Maximum reply 256KiB, exact u32 frame; on failure peer gets EOF or incomplete
invalid frame, not raw error messages.

All socket I/O is nonblocking with a short bounded wait under the absolute
deadline. Revocation gates each chunk by a lock covering only the nonblocking
write; no manager/disk callbacks while holding it. Already delivered bytes
cannot be recalled; partial response is not a valid frame. Trusted
filesystem/manager operations may block and are not guaranteed interruptible;
check deadline, authorization and endpoint after such calls before publishing.
No alternate network or relaxed deadline on transport failure.

## Explicit native client adapter (opt-in)

Only a bound server can call `ReadSession::issue_native_client_handoff` once.
This move-only handoff carries the same nonce, owner/session, actual UID/PID,
directory/socket device+inode and original absolute deadline. Less than
2 KiB strict JSON, no arbitrary path or method. Uses Linux CLOCK_MONOTONIC
within the same time namespace and never extends server authorization. A
trusted native host must transfer these sensitive bytes once through its
independently authenticated channel, not log/persist/cache or expose them
to rendering code. The bytes are **not** self-authenticating. No actual
channel is supplied by this crate. NativeReadExpectation must come from the
independently authenticated native host, not by parsing the handoff itself:
exact owner/session, local server PID/UID and trusted root pathname.

NativeReadClient::from_authenticated_handoff checks strict bounded metadata,
canonical identity, expected same non-root UID, actual path and directory
inodes, mode/type/link count and short lifetime. No client path is accepted
from the handoff; only fixed SOCKET_NAME under independently expected root.
NativeReadClient::read consumes the client attempt. Connect opens a
nonblocking CLOEXEC AF_UNIX socket, verifies endpoint identity before and
immediately after connect, refuses incomplete/backlog/error connection
rather than retrying, and checks kernel SO_PEERCRED UID and exact server PID
before sending the nonce. After connecting the fd identifies the peer; no
path lookup/reconnect is used to receive the response (the server may
normally unlink its socket immediately after producing the response).
The client never changes filesystem entries.

The request is one bounded frame and write half-close. Reply is one bounded
1..256 KiB frame and EOF; truncation, trailing bytes/frames, delayed EOF,
wrong scope, extra fields, management capability/actions or activation are
denied. The existing common projection parser provides the validated
view/inventory stamp (no second parser/model). Optional previous
VerifiedReadInventory from the same exact session enforces strictly higher
view revision, nondecreasing inventory revision and unchanged digest for
equal inventory revision. No projection or guessed state is returned on
failure. New session requires explicitly discarding retired view through
trusted host lifecycle.

Client-local revocation gates request writes and publication, original
deadline gates complete response. Server revocation separately gates its
output; successful server teardown also retires its grant, so client-local
revocation is deliberately independent of that Drop. A host must propagate
actual authority retirement to its client or discard the received view.
Already published bytes cannot be recalled. No retries or automatic fresh
grant issuance; no fallback to a less trusted source. Same UID hostile
races, FD passing, root, a compromised authenticated native host/channel,
and cross-time-namespace handoff are explicitly outside this boundary.
Synchronous trusted filesystem checks are not guaranteed interruptible;
deadline rechecked afterwards. No production caller, listener loop,
management, write or browser/renderer handoff is added.

## Future external UI

Existing manager mutations remain via exact native owner terminal
confirmation with nonserializable confirmation receipt. Never pass approval,
the LocalOwner, secret, arbitrary method or shell into Web or a guest.
A browser still needs separately reviewed authenticated local native gateway
with session and Host/Origin/CSRF checks, bounded schema/response and
revocation. No HTTP, TCP, public/LAN, JavaScript/renderer binding or
production entry added here. Same UID is not browser authorization. This
crate exposes no write operation even to authorized same-UID clients.

## Verification

    cargo test --locked --offline --lib -- --nocapture
    cargo test --release --locked --offline --lib -- --nocapture
    cargo clippy --locked --offline --all-targets --all-features -- -D warnings
    cargo test --locked --offline --features pathname-tests --no-run
    # Linux runner permitting AF_UNIX socket() real pathname creation:
    cargo test --locked --offline --features pathname-tests --lib -- --nocapture

Actual local Rust1.100.1 results: 15/15 Debug and 15/15 Release (14
scenarios + subprocess fixture test harness), Clippy clean; all pathname
feature tests compile. Actual signed synthetic package is installed into a
private temporary Store, opened by the real LocalManager and read via
LocalPresentation, with durable stamp unchanged after IPC. No real data
or execution. Real kernel Unix socketpair with actual child process
inherited bidirectional FD validates positive read and replay refusal;
SO_PEERCRED demonstrates actual same UID, not child PID or protection
against inherited descriptors. Other cases include malformed/duplicate
frames, multiple requests, half-close timeout, scope/nonce, actual foreign
and retired projection, manage projection denial, unsafe/missing fields,
revocation during truncated delivery, deadline from authorization,
endpoint loss after source read, existing file/symlink untouched and
private directory checks. No actual different-UID account (no privilege
elevation) tested.

**Cloud capability limitation:** AF_UNIX socket() fails EPERM here; actual
pathname capability test returns TransportUnavailable without creating a
pathname. The pathname feature actual child/connect test was attempted and
FAILED with TransportUnavailable (test command exit101), not counted as
passed. Pathname inode replacement cleanup test compiles but requires a
runner that permits pathname sockets. Socketpair tests are private test
execution of the same processor, not a production fallback. Separate
real Linux CI runner must run full pathname feature before production
eligibility.

Lockfile retains every registry package/version/checksum from manager lock;
the sole new package is this optional library.

Native client increment verified 22/22 Debug and 22/22 Release (15 original
tests plus 7 client cases), all-feature Clippy and pathname feature compile
pass. Actual kernel socketpair with actual signed synthetic manager/store
reads two independently authorized views and checks the revision fence.
Other cases cover kernel peer PID/UID mismatch, malformed handoff, endpoint
file/symlink/dir mismatch, framing/EOF, management/retired scope rejection,
stamp rollback and cancellation/deadline. Real pathname child native
adapter test (authenticated fixture parent pipe) compiled and was attempted,
but FAILED with TransportUnavailable at pathname bind, exit101; no child
positive connection claimed. Full feature suite on capable Linux CI
remains required:
`cargo test --locked --offline --features pathname-tests --lib`.
