# Private Android history transport and source integration

This increment follows the reviewed local store, service coordinator, and both
engine source candidates. It connects the actual service manager but does not
install a timer, start VPN, or change the ordinary ranking method. UI activation
explicitly opens a current foreground view and uses the same existing poll; the
reviewed Home integration does not add another request or a timer. A local
aggregate is a partial observation, not a provider bill or reconstructed past.
The assembled change is subject to full Android build and device acceptance.

## Rust observations between writes

The existing foreground ranking read can issue one volatile observation
permit every three seconds between durable batches. It uses the authenticated
connections response and the current view, owner, generation, subscription,
time zone and clear epoch. The service never adds a timer or a controller
request. The live reducer consumes the bounded projection directly, without
serializing and parsing it again. The ordinary UID lookup can be shared for
one poll while history still verifies the installed package independently.

Only consecutive positive differences enter the bounded per-axis aggregates.
They survive a flow closing before a write. A reappearing flow starts a new
baseline. An observation cannot advance the durable sequence, settle a pending
receipt or trigger a write. The store retains its 30-second minimum interval
and exact retry rules. A new lease, clock discontinuity or day drops unsaved
totals. Closing the view early can therefore lose the last partial interval.
Flows entirely between samples and bytes before the first observation remain
unobservable. The Go native capture cadence is unchanged.

## Private KAIDL methods

- openTrafficHistoryView(expectedProfileId, viewId): Boolean — exact selected
  and imported profile, random caller view UUID and service manager nonce.
- closeTrafficHistoryView(viewId): Unit — revokes only that view.
- queryActiveTrafficRankingWithHistory(expectedProfileId, viewId):
  ActiveTrafficRanking? — same ordinary foreground rank response. If no
  approved history capture permit, the conventional display-only route is
  used. When capture is approved, Go combined JNI or Rust existing same
  response supplies one bounded sample. No second native response on stale/
  error/cancel. Existing process-wide activeTrafficBusy remains in effect.
- queryTrafficHistory(expectedProfileId): String — versioned typed readAll.
  Offline selected profile read does not start an engine or sample.
- clearTrafficHistory(expectedProfileId, expectedEngine, expectedEpoch,
  expectedRevision): String — exact selected imported profile and durable
  scope/epoch/revision CAS, whole-zero readback; never retries a clear.

The String is an existing KAIDL primitive transport, not untyped data authority.
Four generated Kotlin serializers encode canonical version-1 envelope/ledger/
period/rank. Codec rejects unknown/duplicate fields, noncanonical encodings,
wrong engine/profile/version, incorrect civil calendar ranges, oversized or
unsafe labels, missing/duplicate axis/rank kinds, overflow and nonconservation.
At most three periods, three axes, 18 named rows plus optional Unknown/Other
per axis. Period bytes are checked signed 64-bit; no UID, raw connection IDs,
raw host paths, credentials or native/controller payload. Server measures
actual Parcel.dataSize <=128 KiB before sending; codec caps 60 Ki UTF-16 chars
and 128 KiB UTF-8 first. Client decoder is mandatory:

`TrafficHistoryWire.decodeRead(raw, expectedScope)` and
`decodeClear(raw, expectedScope, expectedEpoch, expectedRevision,
expectedEverRecorded = true)` (clear is displayed only after ever-recorded).
The latter validates new epoch, previous revision+1, full zero and marker.
The durable store previously independently checked whole ledger zero and exact
readback. Malformed wire or transport error is unavailable, never a fake zero.

The UI must resolve manager once per bounded operation, retain exact view owner
and close on invisibility/profile change/connection stop/manager death.
Do not wrap clear or history read in existing withClash's infinite DeadObject
retry; an uncertain mutation needs fresh read/review. The new manager instance
owns its source windows; manager teardown retires its view and local sources.
When the selected profile is explicitly deleted, exact history for both engine
scopes is removed under the existing profile mutex; no other profile or lock
file touched. Cleanup failure leaves the profile removed/inaccessible and
reports only finite redacted warning. No automatic orphan enumeration.

## Attribution and source caveats

No new inventory/controller request is made for node verification. Existing
actual proxy group and successful home selected-leaf readback populate a
bounded <=4096 exact-name cache for the verified ready scope; scope/generation
change or ambiguous names lose the cache. No cache means Unknown rather than
using arbitrary tracker text as confirmed node. Bytes are observed connection
traffic, not proof of exit geography or a billing meter.

Both site paths reuse the existing curated finite purpose-domain catalogue
(shared with design search; parity tests retain all 90 leaf domain packs).
Rust actual verified raw domain can map to catalog service ID or strict
bundled PSL registrable root; no full subdomain, IP literal, URL or path stored.
Go upstream already merges by registrable root, so never infer a subdomain from
aggregate bytes: a root is mapped only if a single explicit covering suffix
has no competing catalogue descendant. For instance google.com and qq.com
mixed services remain Unknown; no uncatalogued raw Go domain persisted.

Package identity uses actual unique OS package owned by known UID, else
Unknown. Live display preserves its existing verifier/labels; the persistent
history path independently uses stricter app/domain/leaf verification.
Same-response source window is confirmed only after exact durable coordinator
receipt, retired on stale/failed/cancelled state; one bounded exact retry may
settle ambiguous commit without requerying/duplicating native input.

## Validation

Direct generated serializer roundtrip from actual store readAll/clear, negative
wire cases, max 180 rows, source adapter and core synthetic tests. Existing
native catalogue parity and APK serializer DEX gate extended to require all
four history classes, generated companions and concrete serializers in minified
Go and pure Rust APKs through already invoked release checks. Actual ARM64
Gradle/KAIDL KSP, minified APK DEX, device Binder and VPN still must be run in CI;
host SDK typecheck alone does not establish those results. The subsequently integrated Home private port now exercises this contract; no
release or device acceptance is asserted by the host fixtures.

Rust Android foreground samples reuse accepted totals when no positive delta is observed. Tracker marks still advance. The first increment copies the totals before mutation so discarding an unpublished sample leaves the accepted window intact.
