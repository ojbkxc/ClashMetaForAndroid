# Optional private Linux plugin inventory IPC

This is an opt-in library, not a daemon, production Web API, Android feature
or runtime host. It depends on the actual rust-plugin-manager and its
separately reviewed presentation module. The optional
`native-inventory-helper` feature builds a local one-shot executable; the
default graph has no new executable. Other OSes expose only
linux_transport_supported=false, not a fallback socket.

The helper requires real terminal consent for the exact private store,
trust digest and endpoint, then uses a private parent/child handoff and
existing-only catalogue open. It will not initialize a missing catalogue,
replace pending metadata, or act on an existing socket. A child verifies
the native parent and one-use local ownership. All commands are read-only;
there is no install, download, arbitrary execution, or browser consent.
Native Linux AMD64/ARM64 PTY acceptance (including actual pathname Unix
socket and verified projection) is required before enabling production
presentation. Unsupported local transport cannot be counted as successful
acceptance.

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

## Optional one-use native localhost Web read adapter

The independent `local-web-gateway` feature is **off by default**. It
shares the existing strict projection parser and actual authenticated
LocalManager/LocalPresentation. Unix IPC path, permissions and dependency
pins remain unchanged. No default executable, listener, daemon, browser
runtime, service registration, proxy/TUN, root or polling; no actual
host-status/Ready claim. Static production WebUI remains OFFLINE and
inert; headless status/readiness remains the separate host evidence
pipeline.

A trusted native host must explicitly authenticate its local operator
and authorize this one read before calling
`LocalWebGateway::bind_host_authorized` with a real, dedicated LocalOwner,
original LocalManager and exact non-root real/effective UID. It constructs
an actual read-only LocalPresentation (manage=false, not caller-provided)
and actual 127.0.0.1 ephemeral TCP listener. No caller-chosen listen
address, hostname or port. The move-only NativeWebReadHandoff contains a
unique 256-bit native-only CSPRNG read secret, independent 128-bit CSRF,
exact owner/session and independent 128-bit epoch. Never serialize,
persist, log, place credentials in page/URL/cookies/DOM/browser storage or
deliver them to an untrusted renderer. Only independently authenticated
trusted native transport may inject the exact request headers. No
production native launcher/authenticated handoff is implemented here;
until one exists real browser access remains unsupported. Loopback
alone is not authentication; TCP has no same-UID peer proof. The native
host must retain authorization, independently verify actual current server/
scope on publication and discard old views on retirement. Loopback
port reuse/response trust are not solved by HTTP headers alone.

One absolute 8-second deadline starts before bind. At most two connections:
optional one harmless neutral GET / (no data, secret, startup or arbitrary
static files), then one authenticated read-only POST /v1/plugin-inventory.
POST requires exact Host/Origin, exact Content-Length: 0, no body, unique
owner/session/epoch/CSRF/secret headers. GET allows absent or exact Origin,
no credentials/body. Deny wrong/duplicate Host, missing/wrong/foreign/null
Origin for POST, malformed/oversized headers, unrecognized names,
queries, arbitrary methods/path, cookies, forwarded/proxy headers,
transfer-encoding, partial data, already buffered surplus and wrong
authorization. Browser Sec-Fetch-Site/Mode/Dest when present must match
same-origin read. No OPTIONS/CORS/redirects, URL tokens or alternate
transport; late pipelined bytes are never parsed and each connection
closes after one response. Actual peer and local accepted socket must be
IPv4 loopback. Local invalid connections can consume the short grant
(no local DoS availability guarantee).

Only after authorization obtains actual LocalPresentation.read, then
uses strict common projection proof: exact schema/scope/stamp,
read_only, management_only, activation null, no actions. No fabricated
status or management action. Response max256 KiB JSON, exact length,
no-store, no-referrer, no CORS, same-origin resource/opener policy,
nosniff, denied frames and restrictive CSP. No reflected errors.
Nonblocking I/O under one deadline; revocation gates writes. On failure,
expiry, abandoned or successful read, gateway drops, revokes its gate
and retires dedicated actual LocalPresentation/LocalOwner. Already
delivered bytes cannot be recalled; native host must not treat a stale
snapshot as current authorization. Trusted filesystem calls may not be
interruptible; no output after discovering expiry/revocation. No defense
claimed against host/root compromise, privileged interception or a
compromised native adapter. Never use this as a browser write/approval
or production authorization bridge.

Verification (explicit feature and Linux non-root host):

    cargo test --locked --offline --features local-web-gateway --lib
    cargo test --locked --offline --release --features local-web-gateway --lib
    cargo clippy --locked --offline --all-targets --all-features -- -D warnings
    CHROMIUM_BINARY=/path/to/chromium cargo run --locked --offline --features local-web-gateway --example local_web_gateway_browser_fixture

Example is explicit synthetic test only, not installed or packaged, and
requires Python Playwright, Chromium and Node. Actual signed fixture store
uses public test-only key and private temporary files. Actual Chromium
navigates real localhost neutral GET and fetches real POST over TCP.
Isolated fixture-only Playwright route continuation injects native headers
into the exact HTTP request (never route fulfillment/fake response, page
code, URL, storage or secret output). It checks no replay and consumes
actual received read-only inventory in existing strict WebUI model in
isolated Node with independent expected scope. No actual plugin execution,
external network or production browser authentication. Example is not
run by ordinary unit test/all-features CI; no fixture in product.
Unix pathname tests remain distinct and require host support.

Actual restored-source Debug 27/27 (22 previous IPC + 5 new HTTP
tests, including 23 invalid request scenarios) and default-feature 22/22
passed. The earlier temporary source before executor reset ran actual
Chromium GET/POST, no replay, existing Web model and unchanged store
successfully; browser fixture was reconstructed and now passes expected
scope through stdin rather than command args. Final rebuilt Release,
all-feature Clippy and Chromium acceptance remain to be run rather than
assuming the earlier temporary evidence covers the reconstructed version.

## Optional one-shot native Web inventory

`lxseek-plugin-inventory-helper --web-live` uses the existing verified store,
explicit native foreground consent and one exact loopback HTTP exchange.
The renderer never receives the opaque native headers; the grant is retired
after use. This is an opt-in read-only snapshot, not an interactive browser
market, persistent listener or write/installation permission. `--html` can
render the verified snapshot. A native PTY regression exercises the actual
loopback read and retirement.
