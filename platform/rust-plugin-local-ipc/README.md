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
not approved. A future production native client must also verify server
peer UID, fixed path/directory/inode, grant lifetime and exact response; the
descriptor is only a bounded request constructor, not a new general client.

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
