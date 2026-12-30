# Service ownership and foreground capture coordinator (not activated)

Prerequisite: frozen five-file traffic history readAll/store candidate. This
patch adds the actual Android service admission path and a pure coordinator,
not a second store or scheduler. No current UI/engine/remote method calls it.

## Authority and entrypoints

`AndroidTrafficHistoryService` belongs to a single RemoteService/ClashManager
instance in :background. Its store/coordinator authority are process singletons,
protected by the private noBackup directory's stable writer lock. The service
uses only the actual selected canonical profile UUID, ImportedDao existence and
settled nonempty installed primary under the existing ProfileProcessor mutex.
The new `tryHistoryAccess` variant is nonqueued and suspendable for the Room
exists check. Lock busy returns unavailable rather than waiting behind a
profile import or retrying. Captures separately check LocalPurposeRoutes loaded
UUID and StatusProvider readyGeneration, plus private process epoch and actual
engine, before and after the bounded native operation. No engine is started by
readAll/clear, which can operate on the currently selected imported profile
even disconnected. Missing/deleted/ambiguous profile cannot be queried or cleared.

Root integration points (not modified here):

1. Instantiate one AndroidTrafficHistoryService per `ClashManager`, in the
   existing `RemoteService` :background process. Do not instantiate a store per
   Activity/engine/sampling callback. On manager disposal retireOwned on a safe
   IO boundary; its immediate retired flag denies new permission/ACK, and
   closes only the manager's own internal nonce, never a successor's.
2. Add bounded, private typed IPC readAll/clear/view open/close with actual
   tested generated serializer/Parcel gate. The immutable public DTO types
   are not Binder transport by themselves. Keep raw connection observations
   inside core. Validate explicit expected profile, engine, data epoch and
   revision when confirming clear; no automatic retry of a mutation.
3. MainActivity's existing TrafficRankingPollGate controls foreground. Open a
   fresh random view only if authorized/current, close on invisibility/profile
   change/disconnect/recreation, and don't create any persistent collector or
   timer. Existing UI `withClash` has unbounded DeadObject retry; for history
   resolve Remote.service.remote.get and manager at most once under a bounded
   foreground operation, do not replay clear after transport failure. For an
   uncertain clear fetch a fresh exact readAll receipt and require new user
   review if needed. Disconnected selected profile read must not depend on
   ClashRunning or start engine.
4. The existing ranking poll can ask `retryPending(profile, view)` before a
   new capture, and `prepareCapture(profile, view)` returns an exact permit
   only when scope/foreground/cadence/lease are valid. If no permit, normal
   live ranking remains unchanged. Do not make another controller call or
   reconstruct delta from top20; each engine source must provide a proven
   same-response aggregate as independently reviewed. For verified package,
   catalog/PSL root and selected leaf labels, source verifier is the only
   authority. Unknown if unsupported or unverifiable; never save raw labels.
5. Pass permit.lease / permit.sequence to source, currentReadyScope(profile)
   and currentDataEpoch(permit) as before/after callbacks. Source supplies
   SourceReceipt(batch, pureExactConfirm). It must be the same pending source
   object and sequence; use no native call inside confirmation. complete
   after core response (and coroutine cancellation check); exact cancellation
   calls cancelCapture. Root must preserve existing ClashManager activeTrafficBusy
   gate, no parallel/native duplicate reads. No read or write after retire.
6. APPLIED/ALREADY_APPLIED -> coordinator calls pure source ACK only if scope
   still ready. Outcome CONFIRMED means durable + ACK. RETRY_EXACT means one
   same receipt retry permitted (no new capture); RETIRED, STALE or
   DURABLE_SOURCE_RETIRED require discard pending source/baseline and a fresh
   verified lease. No fabricated sequence/ACK on THROTTLED, storage error,
   failed first/second retry, or lost foreground/ready ownership. Retry can
   expire (30s from permit); if uncertain durable append was committed, next
   activation reads its exact sequence and re-baselines rather than replaying
   unknown cumulative traffic. No timer, no network/background scheduling.

A commit admitted under actual ready/profile/nonce can finish the one bounded
atomic disk operation while VPN quiesces. Stop does not take the history
monitor or wait for fsync; if readiness changes before ACK, only the partial
old-scope history remains and the source lease is retired. Profile selection
and clear share the profile mutex; clear checks exact revision and epoch (if
a concurrent append won, clear is stale and must be re-reviewed), and a
successful clear defeats late receipts including pending retry.

Calendar policy uses only API21-compatible java.util.GregorianCalendar,
strict known TimeZone identifiers (UTC or named slash IDs; GMT alias mapped
to UTC by host), and SystemClock elapsedRealtime/elapsedRealtimeNanos
(API17+), no java.time/desugaring dependency or minSdk change. Unsupported
timezone shape refuses recording and does not re-bucket prior history.

Tests use actual coordinator/store/ConnectionScope and synthetic private
fixtures: concurrent clear/append, ready loss during committed write, late
view/capture, changed profile/engine/ready generation, uncertain one-retry,
restart/ack failure, 30-second cadence. Android adapter compiled against
SDK35 with narrow inert service dependency signature fixtures (not a complete
Gradle build or running Room/Binder). Remaining actual device tests include
foreground visibility, manager death/rebind/profile lifecycle, Android
AtomicFile interruption, profile deletion cleanup of both engine histories,
privacy/size and R8-preserved IPC. No production source authority activated.
