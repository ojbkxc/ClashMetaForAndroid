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
