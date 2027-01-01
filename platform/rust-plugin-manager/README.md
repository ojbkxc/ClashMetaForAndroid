# Optional local plugin metadata manager (Linux candidate)

Exact reviewed source baseline 68e9ebb1ad1a4efd93ae51fd1898092bf36d6b2b.
This independent crate turns the already-tested `rust-plugin-package`
private catalogue into a real, bounded process-local host API. It does
not create another persistent authority, download packages, install a
service/application, start a WASM worker, grant runtime permissions,
make an AIGX call, open any network listener, read user subscriptions or
secrets, or expose a guest command. Linux ordinary non-root owner only.
Other platforms have no manager implementation. No dependency or build
edge from either APK or the networking hot path.

## Local owner, review, confirmation

One trusted local provisioning process supplies the real canonical private
root and a current `TrustStore`, plus explicitly selected signed offer
bytes with known trusted source identities. Root, setuid mismatch and
unsafe directory/lock are denied. Open acquires the actual single
`PluginStore` OS lock; this manager may not coexist with an independent
owner/controller that has running workers. The opaque non-serializable
`LocalOwner` is held by the local trusted host, with ordinary OS UID and
process identity checked before each request, two CSPRNG scope tokens for
owner/session, and an independent explicit revoke/close boundary. No raw
UID, file descriptors or OS privileges are sent to a client. This is an
in-process host API, not a proof that an arbitrary remote UI is
authenticated. A future local IPC/UI adapter must authenticate that peer
and keep the owner capability and human approval inside its trusted
boundary, never expose them to a guest or renderer.

Immutable offer input is limited to 64 unique signed plugin ids and 64 MiB
total; signature verification and scope checks run on actual offered
bytes. No arbitrary path/URL field in the requested action. Refreshing
trust roots or offers requires retiring the old owner and opening a new
one; a request from an old session is rejected. Inventory is bounded by
catalogue/offer limits and on-demand; no periodic worker. Data
projections contain at most 32 exact requested label pairs.

Typed actions: Install, Update, Disable, ReopenInactive, Remove,
one-step Rollback. No Enable or Activate; the whole inventory is
management-only, no worker-health inference or activation receipt. Each
request supplies the exact owner/session, unique bounded lowerhex native
request id, actual displayed catalogue revision+digest, stable plugin
identity, expected previous digest and exact proposed next digest
(Disable/Remove have no new payload target, review shows actual post-state
metadata). At most one review per owner, 256 unique request ids/session,
30 second monotonic expiry. Stage review using the existing store and pure
catalogue planner; check actual signed previous/new metadata (including
source/key digest, pack/manifest/payload digest, required/optional
capability diff and newly required permissions), operation and exact
expected next catalogue stamp. A one-shot random challenge and canonical
review digest bind every field. No stage/write/worker execution during
review. Failed or duplicate requests do not auto-retry.

The opaque move-only `OwnerConfirmation` is produced by the actual
local terminal path (requires real TTY stdin/stderr, rehashes the
displayed review, bounded wait/line read and exact typed
`approve <review digest>` or `cancel <review digest>`). Nonterminal pipe
cannot grant approval. It is never constructed from a renderer's JSON.
A future trusted native UI needs separately reviewed real human approval
adapter before exposing the manager. Test-private fixture confirmations
are not exposed by the production API. When approval/denial/expiry is
settled, the challenge is consumed; no repeat commit. Review input and
receipt contain only public/approved plugin metadata (not secrets or
payloads). A user with the same privileged local host/UID is the explicit
OS trust boundary, not an adversary isolatable by this API.

## Actual receipts and readback

On apply, require current owner scope, exact retained review digest,
unexpired challenge and unchanged authoritative `CatalogStamp`.
Call only the already-tested store operation. Report Applied solely after
the real store's exact committed operation, digest and new stamp match
the plan, the reopened authoritative catalogue stamp agrees, and
signed installed metadata matches the reviewed after-state (removed
row must be the exact tombstone). Unknown if any ambiguous
durable/readback failure; never re-execute automatically. A known
precommit failure retains prior catalogue and is Failed. User cancellation,
stale review, denied authorization, corrupt signature/bytes/token scope,
nonterminal approval and unsupported operations do not write. Host checks
the authoritative state again on a separate inventory read before UI
reports a result. A real package registry may be empty; never invent
installed entries/capabilities and never claim the plugin was enabled.

Installed and Disabled rows require actual current signed metadata
verification (new metadata-only store inspect API, no disabled payload
exposure). On failed trust verification/record damage report NeedsRecovery
with no package metadata or action; no fake Ready or implicit recovery.
Removed tombstones are kept as anti-rollback history but are omitted
from installed rows. A fixed catalog offer may show unavailable; it may
not create an active package. Disable changes only durable authorization
status; reopening only restores Inactive after exact verified review.
Actual worker retirement must be separately integrated and attested before
this API is used by a combined runtime host. This first management-only
adapter contains no worker authority by design.

For a signed data catalogue, explicit on-demand read of the current
verified stored data package and host-provisioned native label catalogue
returns paired native identity+canonical native label and separate
signed supplemental text for the requested exact IDs/locales. Also carries
actual scope, inventory stamp, pack digest and management-only marker.
Never render plugin text as identity/action/link or change routing. No
data activation, consumer receipt or actual worker is claimed; retire
the projection when the trusted scope, native registry, permission or
catalogue changes.

## Validation/limits

Pinned Rust 1.100.1, optional Cargo.lock:

```sh
cargo fmt --check --manifest-path platform/rust-plugin-manager/Cargo.toml
cargo clippy --locked --all-targets --manifest-path platform/rust-plugin-manager/Cargo.toml -- -D warnings
cargo test --locked --manifest-path platform/rust-plugin-manager/Cargo.toml
cargo test --release --locked --manifest-path platform/rust-plugin-manager/Cargo.toml
```

Synthetic public Ed25519 fixture key only. Actual Linux temporary private
directories/locks/atomic file commits, signed metadata and receipt
readback, disabled inspection, upgrade permissions diff, explicit
rollback/remove, exact stale/replay/tampered review/cancel/expiry/
revocation rejection, unknown durable stage preservation, actual source
revocation NeedsRecovery, data native identity, bounded local descriptor
input. A real child process/PTY exercises the public interactive terminal
confirmation path with synthetic explicit approval input and the parent
reopens the actual installed catalogue; no real user's approval is
simulated as production authorization. No daemon/server/worker,
untrusted remote caller, GUI transport or native Windows/macOS/Android
storage is tested or advertised.

## Opt-in local Linux CLI (metadata only)

The separate executable is omitted by default. A native Linux owner may
build it explicitly:

```sh
cargo build --locked --release --features local-cli --bin lxseek-plugin-manager
```

No daemon, port, guest command, network retrieval, WASM execution, router,
privileged action, private signing key or runtime authorization is available.
Other platforms return unsupported rather than using the Linux store.
Do not invoke the tool as root or setuid. Its scope is the ordinary local OS
owner; a malicious process with that same UID is outside this protection
boundary. Keep store ownership and the standalone CLI outside a renderer,
guest or agent's control.

Before first use, explicitly create an empty, owned 0700 directory with an
absolute canonical path. The first invocation initializes the private empty
catalogue; a nonempty directory without a valid catalogue is never guessed.
Separately create an owner-only 0600 **public-key trust file**, outside the
store, under an owned/non-writable canonical directory. Independently
authenticate the publisher's public key and allowed stable IDs before
accepting that trust file. There is no built-in production key, automatic
trust-on-first-use, private key input, source discovery or network fetch.
Schema 1 contains exactly:

```json
{"schema_version":1,"sources":[{"source_id":"reviewed-source","signer_id":"reviewed_signer","public_key_hex":"<exact 64 lowercase hex characters of the verified Ed25519 public key>","allowed_ids":["publisher.plugin"],"revoked":false}]}
```

The placeholder is deliberately **not** a key. Entries may be explicitly
revoked; the manager never interprets missing trust as successful removal.
The SHA-256 of the exact reviewed JSON bytes must be supplied on every
invocation. This is a local binding, not a way to authenticate a publisher
without independent evidence. The immutable in-memory trust snapshot and
exact signed LXWP bytes are used for the one operation. A changed trust file
observed after TTY review aborts before apply. Same-UID external edits are
not a supported live revocation channel; future daemon integration needs a
single live trust authority and serialized grant/revocation lock.

All paths must be canonical absolute local paths. Inputs must be bounded,
owned regular files without symlink/hard-link aliases, unsafe ancestor
permissions, devices, FIFOs or other-writable permissions. Trust is capped
at 64 KiB/64 sources, an offer at the existing LXWP frame limit. The only
candidate is the user's explicitly named signed package outside the store.
Do not pass account credentials, URLs or access tokens in arguments.

With `P=lxseek-plugin-manager`, `STORE` and `TRUST` the explicit paths
and `SHA` the reviewed trust digest, use:

```sh
"$P" --store "$STORE" --trust "$TRUST" --trust-sha256 "$SHA" list
"$P" --store "$STORE" --trust "$TRUST" --trust-sha256 "$SHA" list reviewed-source /absolute/candidate.lxwp
"$P" --store "$STORE" --trust "$TRUST" --trust-sha256 "$SHA" install publisher.plugin reviewed-source /absolute/candidate.lxwp
"$P" --store "$STORE" --trust "$TRUST" --trust-sha256 "$SHA" update publisher.plugin reviewed-source /absolute/new.lxwp
"$P" --store "$STORE" --trust "$TRUST" --trust-sha256 "$SHA" disable publisher.plugin
"$P" --store "$STORE" --trust "$TRUST" --trust-sha256 "$SHA" reopen publisher.plugin
"$P" --store "$STORE" --trust "$TRUST" --trust-sha256 "$SHA" rollback publisher.plugin EXACT_PREVIOUS_PACK_SHA256
"$P" --store "$STORE" --trust "$TRUST" --trust-sha256 "$SHA" remove publisher.plugin
```

Rollback requires the prior exact pack digest from a verified earlier
inventory/review, not a version-name guess. Remove changes catalogue
metadata/tombstone only; no arbitrary filesystem delete/purge command.
Reopen returns **Inactive**, never Active. Both list modes return the actual
`ManagerView` on stdout; candidate listing only reviews verified metadata
and never stages an installation. Mutations print the full review/hash
(including before/after catalogue and permission delta) on the real TTY
stderr. Typing the exact `approve <review_sha>` or `cancel <review_sha>`
on the same terminal is required. Piped approval, unattended auto-approve,
and caller-specified approval strings are not supported. The operation has
one owner, a bounded review expiry, one-shot confirmation, actual local
store CAS and readback. It returns the existing `ManagerReceipt` JSON on
stdout; consumers must not treat the receipt's installation state as
runtime activation. A lost receipt or uncertain write requires fresh
`list`, never blind retry.

Exit codes: **0** verified result (including an empty inventory); **2**
invalid/bounded input; **3** denied/unauthorized/expired; **4**
unavailable/unverified; **5** conflict or another owner holds the lock;
**6** recovery required, unknown outcome, or an installed item whose
current signed trust cannot be verified. The CLI does not delete or replay
an ambiguous pending file. A trusted native tool or Web renderer cannot
convert these management receipts into permission grants or execution.

Tests build the actual binary and use real child processes and PTYs,
temporary private stores and a public synthetic signing key/label-only
data pack. No production key, package or privilege is involved:

```sh
cargo test --locked --features local-cli
cargo test --locked --release --features local-cli
```

This provides a finite standalone Linux management entry point, not a
released host service, production trust policy, Android runtime or
Windows/macOS storage adapter.


### Actual installed-author fixture: exact release-preparation handoff

The optional `installed-host-fixture` test feature alone selects the
existing offline `rust-plugin-release-prep/rank-manifest` library for
static preflight of the actual normalized compiled guest and exact selected
source-artifact bytes. It compares the canonical manifest to the independent
existing rank wire oracle, verifies source/payload/manifest receipts, and
compares the exact domain-separated unsigned message with the actual
separately installed offline publisher's output. The existing public
test-only key signs that exact message in memory, tampered signature is
refused, publisher assembles/verifies signed bytes, and existing installed
rank owner PTY/worker/install-disable-reopen/readback tests continue on
the same pack. This joins preflight and actual signed lifecycle evidence;
no source-tree/compiler provenance, real production key, publication,
platform browser/SIM support, or live proxy is claimed.

The test executable may include Wasmi for static inspection; this is not
a production manager dependency or guest execution by the preflight.
Before packing, the bundle job checks actual selected production
`local-cli` and `rank-cli` dependency graphs reject release-prep and
WASM runtime dependencies. Actual worker remains the independent
existing optional runtime. Base app/Android, standalone viewer, manager
default and release channels are unchanged. Regenerate/review the
independent manager Cargo.lock for its new optional fixture-only dependency
before locked tests; do not silently change production pins.
