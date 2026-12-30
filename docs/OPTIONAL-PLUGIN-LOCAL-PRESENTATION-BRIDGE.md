# Optional plugin local presentation bridge — isolated Linux candidate

Predecessors: exact 68e9ebb UI/model and the separately reviewed
rust-plugin-manager candidate. At review time main 40f0da03 has identical UI
preimages; manager patch must be applied first.

## Authority and platform boundary

This module is an **in-process** composition of the actual optional Linux
LocalManager + unforgeable process-local LocalOwner. The host must establish
trusted local owner/OS/session and its explicitly authorized read/management
capability before constructing LocalPresentation. It borrows the exact manager
and owner for one session; no duplicate catalogue, process state, trust store,
native permission issuer, durable state or runtime. Drop/retire revokes the
manager scope and outstanding plans. Same-process LocalOwner proof is not an
OS/browser network authentication mechanism.

No production HTTP/socket, browser integration, Android port, daemon, shell,
root, WASM, data activation or guest execution is added. Current Web production
entry remains disconnected and no plugin nav is added. Existing rust-local-ipc
is read-only status with AF_UNIX peer UID, bounded one-frame grant and owner
revocation; it does not authorize plugin operations. A future Linux local
operator adapter must use a dedicated authenticated local channel (private
socket directory/UID+peer credentials, scoped grant, bounded frame/deadline
and revocation) or trusted native in-process invocation. Never expose this
LocalOwner as a serialized token. Desktop WebView must use a narrow authenticated
native adapter; headless browser needs separately reviewed authenticated
local gateway with Host/Origin/CSRF/session protections and native owner
approval. No public/LAN/default listener, arbitrary method/file or direct
browser approval. Platform constraints from preceding UI docs remain.

## Typed pipeline

1. The trusted host constructs LocalPresentation against actual manager and
   LocalOwner; read(scope) asks manager.inventory, maps actual signed verified
   package summaries to private Web projection (schema1, owner/session,
   monotonic view revision, exact durable CatalogStamp revision+digest).
   Native signer/source/payload authority remains in manager; it is not exposed
   through renderer payload. Never reopen a Disabled package merely to inspect its metadata. Manager's inspected summaries already bind exact signed record
   and stamp. Read-only filters all actions. Unknown/malformed unavailable.
2. The host injects an explicitly authenticated typed bridge closure into
   PluginLocalHostPort. No default implementation, fetch, postMessage,
   WebSocket, URL settings, background poll or secret in the page. Port read
   calls only the actual adapter. Scope strings fence the view, they are not
   bearer credentials.
3. A validated UI review captures exact current owner/session/view revision
   and durable inventory stamp, ID, action, independent old/new kind/ABI,
   version, signer, digest and required/optional declared capabilities and
   differences. The native adapter serializes that bounded proposal to
   review_on_terminal(scope, bytes <=16KiB). LocalPresentation recomputes the
   proposal from its exact projected view and uses the real manager to plan
   (request ID minted by host secure RNG, CAS against actual store). A fresh
   trusted terminal owner reviews exact native ReviewView, including native
   signer/channel summary and newly required permission changes, and types
   the actual challenge digest. There is no renderer-approved bool or API
   that mints a confirmation from browser content. Fixture approval is
   compiled only under cfg(test).
4. An approved review returns an exact echo and native request ID, retaining
   the unforgeable OwnerConfirmation only in the host. Port validates scope
   and echo against the original immutable proposal and lets the presentation
   session expect that ID; a stale/cancelled/foreign review never invokes
   commit. Native commit accepts only scope + one request ID (not operation
   parameters). Real manager consumes the confirmation once and commits or
   refuses. Bridge verifies receipt review_sha, action, scope, request ID,
   before/observed/proposed stamp plus actual new signed readback target
   operation state. Explicit failure requires unchanged durable stamp and
   contradictory target success is not a failure/success receipt. Uncertain
   result retires authority and no replay.
5. Port settles only exact native receipt and independently returned real
   ManagerView. JS checks fresh revision, durable CAS stamp and exact target
   result. View controls remain pending until the actual result; never
   consider resolved Promise or successful download a committed operation.
   Closed/foreign sessions discard late results. Explicit host retire is
   invoked once; if transport died host's independent grant expiry/revocation
   remains required.

Current manager is **metadata-only**. Projection exports management_only true,
activation null, no enable/runtime/worker status, installed metadata only
caption, and explicitly allowed install/update/disable authorization/remove.
A verified store disable is not a worker stop; remove is metadata tombstone,
not physical purge. Existing manager ReopenInactive and Rollback are omitted
rather than mislabeled as Enable. Future runtime/typed data consumer requires
actual separate live lease/readback, never guest receipt alone.

The real manager supplies complete required/optional capability sets. UI
verifies declared union, independently shows required/optional and an
optional-to-required change even if union unchanged. Native owner review
already uses the real manager PermissionDelta. UI remains presentation,
not permission authority.

## Verification

Rust 1.100.1, exact manager source SHA832c1c56201d70eb28894808562080838e76d85a980c4fa4c972be61c54c6b33
before the presentation module, package/store/lock unchanged from manager lane:

1. PLUGIN_PRESENTATION_FIXTURE=/absolute/test-only.json cargo test --locked --offline --lib
2. cargo test --release --locked --offline --lib (same optional fixture env)
3. cargo clippy --locked --offline --all-targets -- -D warnings
4. PLUGIN_PRESENTATION_FIXTURE=/absolute/test-only.json node --test platform/web-ui/tests/plugin-model.test.mjs platform/web-ui/tests/plugin-local-port.test.mjs platform/web-ui/tests/plugin-manager-fixture.test.mjs
5. CHROMIUM_BINARY=/path/to/chromium python3 -B platform/web-ui/tests/plugin-view-browser.py --manager-fixture /absolute/test-only.json
6. Compile OptionalPluginPresentation.kt + native JUnit test with Kotlin2.1,
   JVM21, SDK35 and JUnit4; no Android instrumentation included.

Actual candidate: full manager 14/14 Debug + 14/14 Release (10 original
manager including real native-terminal test + 4 presentation tests),
Clippy clean; Node29 model/local port + 1 actual Rust fixture = 30/30,
Chromium9/9 incl full metadata-only Web flow consuming real optimized Rust
signed synthetic Store install-disable-remove readbacks, Kotlin16/16.
The fixture is actual signed synthetic bytes with public test-only key,
private temp store, real manager plans/receipts and cfg(test) operator fixture;
browser replays those immutable readbacks through the real DOM/typed port,
not a deployed/native browser bridge. No actual user account, network,
runtime/worker activation, device test or installed plugin delivery claimed.
