# Local observed traffic history: Rust sample boundary (candidate)

This is a bounded adapter for the **existing foreground** Rust controller
observation. It is not a new poller, packet capture, proxy, traffic ledger,
automatic exporter or source of billing data. No product history write or
UI wiring is enabled by this candidate. The optional core capture request is
now available to the future authorized service integration; ordinary rank
reads without it are unchanged.

## Actual source semantics

The pinned Meow revision is
`5ace53975cb654b8d26b7359bbe7390cb2c7ef61`.
Its `crates/meow-tunnel/src/statistics.rs` defines `ConnCounters`
with cumulative per-direction atomics and creates a fresh UUID v4 per
API-tracked connection. `active_connections_view` borrows the current live
DashMap while serializing; it is not an atomic census of a time interval.
A flow closed between observations cannot be recovered from that list.
The existing `RustConnectionDetailsParser` verifies the pinned response
envelope, stable UUIDs, nonnegative counters, current recorded policy
chain and Android owner metadata; an empty response cannot prove there
was no traffic.

The same native `Statistics` also keeps cumulative per-leaf-proxy
(`chains[0]`) totals for the lifetime of the tracked tunnel, including
closed flows and proxies removed in a reload. These are independent from
the live tracker and already include bytes of surviving flows. The
existing `RustActiveTraffic.nodes` takes only the current top twenty native
node totals for display. That truncated value is not a safe input to a
historical delta reducer. Neither add those totals to per-flow deltas nor
treat the other hops of a policy chain as additional bytes. The captured
leaf is the recorded policy at observation, not proof of physical egress.

The pinned Android FFI's unrelated traffic ledger records daily
app/host/route/interface history and exposes raw read/clear APIs. CMFA
intentionally forces that ledger and connection notes off (see
`core/src/rust/android-privacy.patch`). Keep them off. Do not enable
persistent native connection metadata or per-connection history.

## Owner and transaction contract

1. Use one authenticated, generation-checked local observation of
   `/connections` in the already-authorized service foreground sampling
   path. `RustTrafficCaptureRequest` is optional on the existing
   `Clash.queryActiveTrafficRanking` path; provide it only when the service
   storage lease's cadence gate permits a capture (currently 30s except
   its first-positive policy), not on every visible-list refresh. The
   authenticated `TrafficRead.connectionsDocument` is the one original
   read. Capture its actual receipt clocks, accept the ordinary rank
   parser/reducer first, then reuse that exact document for the private
   history projection. No capture occurs from its no-document fallback.
   The existing `/statistics` read remains an independent live node total.
   A rejected history projection does not invalidate an already completed
   live rank; cancellation and endpoint identity change still invalidate
   both. No raw controller document leaves core. Never add another
   controller request solely for history. The service must independently verify the
   same engine/profile/actual owner epoch and load generation before and
   after capture, cancellation, and durable append.
2. The real storage authority issues scoped activation with its current
   independent clear epoch, immutable local calendar basis (zone ID),
   and exact next durable sequence. The same active owner maintains a
   single `RustTrafficDeltaWindow` per scope/clear epoch. Replacing it
   within the same lease requires authoritative readback of the next
   sequence, retirement of any pending old window, and a fresh baseline.
   A Binder manager's arbitrary per-instance ID is not by itself proof of
   a service-owner epoch.
3. Capture actual monotonic time and wall-clock milliseconds together on
   receipt of the controller response. Feed the ordinary trusted JSON
   parser, bounded to 4096 records and the existing HTTP body limit.
   Both clocks must advance coherently. For Android's actual minSdk=21,
   derive local days with a strictly validated TimeZone and proleptic
   GregorianCalendar, not API-26-only java.time or an invalid-ID
   TimeZone fallback to GMT. First observations, previously
   unseen or missing trackers, reset counters, midnight crossings and
   material wall-clock changes are conservative baselines: do not assign
   ambiguous old bytes into a new day. An empty/malformed read is not an
   assertion of no traffic. Incomplete coverage remains explicit.
4. The core adapter yields only one pending aggregate batch: scope, data
   epoch, sequence, capture clock, zone and nonzero per-dimension sums.
   All three independent dimensions conserve the same observed upload and
   download bytes, with unknown attribution represented by an empty label.
   Never sum the dimensions. The core keeps only sample-local projections
   and bounded tracker high-water marks in memory (hard maximum 8192).
   It does not expose raw IDs, UID, endpoint tokens, full hostnames, paths,
   arbitrary rule contents, or chain lists to the history writer. No
   per-flow marks or raw controller response are durable.
5. Labels require the existing exact local package/UID verifier,
   trusted profile-leaf label verification, and a strict public-suffix
   registrable-domain or approved catalogue service ID projection. The
   current live `rankingSite` helper deliberately falls back to the raw
   host/IP; **do not reuse its fallback** for persistence. No reverse DNS,
   destination IP/URL or arbitrary host-derived service guessing. Unknown
   or changed attribution stays unknown for that interval. Use a bounded,
   verified label only; no logs or external sharing.
6. Under the service owner/effect single-flight boundary, append the exact
   batch transactionally with the storage authority's current scoped lease
   and idempotency sequence, then confirm the corresponding applied (or
   already applied) receipt before advancing in-memory high-water marks.
   A write rejection or ambiguity keeps the original pending batch. Retry
   only that exact batch and settle through durable readback. Never replay
   it into a different clear epoch, owner, profile or calendar basis.
   Discard it on verified scope retirement. Never hide retained committed
   history because a read was empty, delayed, rejected or failed.
7. All resulting historical periods are *observed partial traffic*,
   including today's counts, the current month and previous month.
   Only the durable storage/query authority assigns the Gregorian calendar
   buckets, retention and clear receipt. The window contributes deltas
   from the same observation interval known to fall within one local day.
   It never fills missing observations, historical pre-clear bytes or
   assigns ambiguous elapsed bytes between days. No additional periodic
   background sampling is introduced. Short flows, unobserved intervals
   and restart/clear baselines can undercount. Do not present this as a
   whole-session total, exact per-interface byte counter or invoice.

## Verification boundary

The JVM candidate test compiles the actual pinned-response Kotlin parser
and shared observation model, the new pure delta window, and the existing
bounded HTTP parser (endpoint signature fixture only; no socket or
endpoint is instantiated). Eleven deterministic synthetic window tests cover
positive deltas/zero baseline, clear and same/new owner control, stale
sample/receipt, durable sequence resumption, exact pending retry, missing/
reappearing tracker and reset counter, midnight/wall clock, privacy and
conservation, cancellation/malformed/duplicate/overflow limits and 20/500/
4096 trackers including distinct labels and retired-ID pressure, plus
explicit UTC+08:00 day rollover and invalid-zone rejection. The ordinary
RustControlTest local loopback fixture additionally checks exact existing
GET counts, absence of collection clocks without capture, native node
totals separate from observed deltas, exact pending receipt preservation,
strict history malformed/retired scope fallback and cancellation/engine
invalidation. These fixtures use fixed synthetic responses and no actual
proxy traffic, external destination, system networking changes or account.

The test proves the adapter's process-local behavior, not the Android
Room/SQLite durable transaction, actual UI, release APK, full-session
traffic, native data-plane measurement or power-loss recovery. Those
require the separately integrated storage receipt and device verification.
