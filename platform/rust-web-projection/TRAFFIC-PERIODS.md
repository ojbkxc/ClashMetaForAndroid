# Local observed-traffic period contract (candidate)

This is a pure host-domain readback/projection helper. It adds no collector,
persistent storage, daemon, native traffic/controller calls, IPC permissions,
AI controls, background polling, browser listener or change to the production
Web projection. Android's aggregate store remains its single write authority.
Future desktop/Linux services own their own single store and adapt verified
readback to this shared model; do not maintain a parallel ledger in this
projection or the page. No real user traffic or device is tested here.

## Storage/observation boundary

* Scope by engine (Go/Rust) plus persistent subscription profile ID, and a never-reused independent
  random data epoch. Owner/generation/revision and batch sequence fence the
  live observer; exact epoch + storage revision fence a transaction and the
  returned history view. Engine restart/reload does not clear history.
* Store only verified partial observed-byte deltas, never raw connection IDs,
  URLs, remote IPs, user credentials, payloads, timestamps per request or
  individual browsing/connection histories. The observer alone may transiently
  retain bounded UUID/high-water state for deduplication; it does not replay
  stale or ambiguous samples. Exclude unproven deltas rather than inventing
  exact traffic during first observation, resets or unclear attribution.
* Each day has upload/download totals; each of applications, websites and
  nodes independently conserves those exact observed bytes (including one
  unknown and one explicit other bucket). Never sum dimensions together. Use
  viewer-authorized reviewed labels, not raw config/auth/host identifiers; when
  unavailable/redacted, merge into unknown. Exact source identity and privacy
  authorization are host obligations, not established by label syntax.
* 32 named keys per day per dimension, UTF-16 <=128 and UTF-8 <=256 bytes,
  plus unknown/other. An excess distinct key must be accumulated in other
  rather than evicting or losing measured bytes. An overflowed category is
  partial even if some dominant entries are present. Counter overflow fails
  closed rather than wrapping. Upload, download, their combined sum, and
  revision must fit the shared nonnegative JVM Long range (2^63-1); no
  saturation or wider Rust-only readings masquerade as exact compatible values. Persistent size/IO/lock
  limits and atomic error handling remain host responsibilities.
* Rolling retention: keep this calendar month and previous month (at most
  62 days). Read never deletes data. Only a verified forward natural-month
  transition at a successful write transaction may atomically remove days
  earlier than last month. Clock rollback, invalid clock, civil time-zone
  change or incomplete transaction cannot authorize pruning. Never create a
  shadow archive. Retain a monotonic has-ever-recorded marker even when
  rollover or the user's explicit clear removes every bucket.
* Calendar: platform resolves trusted local Gregorian date against the
  ledger's established IANA/OS zone basis, including DST. It must verify that
  basis with its actual timezone database; syntax check alone is not proof.
  Do not silently reinterpret old buckets when the device changes zone. Read
  in the stored basis or report unavailable during an ambiguous transition;
  any new basis needs a separately verified explicit migration/clear
  transaction. Do not guess from offsets or invent per-day usage when sampling
  crosses midnight. Baseline anew or mark discarded ambiguous delta partial.

## Read and clear interop

The trusted host obtains one atomic durable query of every row in the requested
date range, not top-N rows. For the actual Android store's already-projected
`readAll`, adapt its immutable ledger DTO to `ReadAll` and invoke
`from_host_read_all`: validate exact scope, marker, sampled-only coverage,
three distinct expected ranges, named row uniqueness/order/cap, conservation,
and today being a subset of current month. Do not re-aggregate month totals,
replay them as deltas, or maintain a duplicate Rust ledger. The pure daily
bucket `project` entry is for a trusted host that owns its own day-bucket
authority, not a parallel write path for Android. Both return immutable
`PeriodViews`; internal engine/profile/epoch/revision cannot appear in UI JSON.
The DTO carries the platform wall-clock read time and explicit resolved civil
day; the trusted adapter must compute that day using the established zone and
fence publication. Neither milliseconds alone nor a syntactically valid zone
prove actual civil time. Gregorian day keys align the Android YYYYMMDD range
1970–9999. A previous-month range before 1970 is unavailable.
On I/O failure, uncertainty, engine/profile/epoch/revision,
zone or civil day mismatch, do not create fresh period data. The projection
validates bounds, uniqueness, checked totals, and returns three views:

- Today: current day only.
- This month: first day of current month through today (inclusive).
- Last month: previous month first through last day (inclusive).

This is always observed partial, not total network accounting or billing.
NoObservedBytes means no bytes recorded in this period, not zero real traffic.
Missing/unavailable storage is not a fabricated zero. Before first recorded
traffic, hide the ranking card entirely; after first use, preserve the card
with empty state even after clear/rollover. Use has-ever-recorded marker; do not
infer it from the currently selected period. Same-profile last snapshot may be
shown as stale if platform permits, never after a different data epoch or
profile and never relabel stale as fresh.

Each dimension outputs at most 18 named rows plus unknown and other (20 total),
sorting descending exact sum then UTF-8 byte lexicographic label order (not
UTF-16 surrogate ordering). Omitted known names remain counted in other; never
call these definitive all-traffic ranks. Counters serialize as decimal strings
and exact comparisons use widened or arbitrary-precision integers. Internal
engine/profile/epoch/revision stamp is not serialized in display output. Existing
active-connection scope remains separate and unchanged.

Clear is only a separate explicitly authorized current-profile transaction,
not a read operation or period filter. Under the owner/store lock: CAS the
expected current engine/profile + old epoch + revision, gate old collector tokens,
atomically clear every retained bucket and replace epoch with a new host-minted
never-reused value, increment revision once, preserve has-ever-recorded marker.
Only produce a verified receipt after independent durable readback of exact
new epoch/revision/engine/profile, whole retained-day and row inventories zero,
same calendar and marker. A visible empty month, I/O success without readback, rejected CAS,
concurrent collector update, timeout or uncertain write is not evidence of
clear success. Reconcile under the owning store; do not replay an old batch or
claim deletion based on a cached view. Future platform binding must add its
own explicit permission/readback/transaction tests.

## Verification

Rust fixed dependency lock unchanged; synthetic calendar/leap/year/62-day,
epoch/profile/revision/time-zone/day mismatch, marker, first-use, deterministic
UTF-8 ties, redaction, conservation, cap/overflow, exact decimal counters and
whole-ledger clear receipt tests. No real storage clear/rollover implementation,
active collector, users or device validated by this pure helper.

### Cross-language fixture acceptance

`tests/fixtures/TrafficHistoryInterop.kt` is compiled together with the actual
Android `TrafficHistory.kt` and `ActiveConnectionDetails.kt` sources, and
exercises the real store on an in-memory atomic blob fixture: leap February
through March, more than 32 labels/day, named/unknown/other conservation, UTF-8
ties including valid supplementary Unicode, stale revision/retired-epoch
clear/write rejection, durable whole-ledger readback after clear, marker,
Go/Rust isolation on same profile UUID, and a real JVM America/New_York spring
DST transition across 01:59→03:01. Synthetic independently minted random epochs
are emitted only as stable E1/E2/E3 fixture aliases after actual uniqueness and
rotation assertions; no real identifiers. Actual Kotlin outputs the TSV
checked in alongside it. The Rust test
`actual_android_store_read_all_goldens_match_shared_rust_projection_and_clear`
consumes the records through `from_host_read_all`, compares its entire exact
display JSON against independently supplied synthetic day buckets, and checks
clear proof and the empty marker state. Actual Android fixture labels are
synthetic viewer-reviewed aliases for comparison, not permission to disclose
future private package/service IDs. The Android Go durable store now only
accepts catalogue-verified service IDs for named website rows; unknown and
other remain conserved, while the Rust source can retain separately verified
PSL roots. The Go DST producer derives service:openai from the existing
PurposeDomainCatalog covered root and rejects an arbitrary raw root and
unknown service ID without advancing the ledger. The test-only Rust consumer
explicitly uses the existing reviewed OpenAI display alias rather than
publishing the raw colon-bearing ID; the remaining Go unknown bytes are exact.
The synthetic Rust fixture root labels are test values, not proof of PSL
resolution. No production alias table or duplicate durable identity checker
is added here: source admission is the one Android store authority, display
review is the existing Web projection boundary.


Run the producer and consumer together using the fixture script. Requires an
installed JVM Kotlin 2.x compiler and JVM standard-library jar (matching the
Android project) and optionally preinstalled Android SDK jar; actual sources
are compiled in one module because store types are internal. The producer
output MUST byte-match the checked synthetic TSV before test execution. The
Rust-only test always consumes the checked fixture even when JVM compiler
isn't provisioned; it must not be represented as a fresh producer execution.
No Android instrumentation or actual filesystem/traffic device validation is
claimed.

Reproduce from repository root:
```sh
export KOTLIN_COMPILER_CP='/path/to/kotlin-compiler-and-dependencies/*'
export KOTLIN_STDLIB='/path/to/kotlin-stdlib.jar'
bash platform/rust-web-projection/tests/fixtures/check_android_history_interop.sh
```
The producer requires a JDK supporting JVM target 21. For a separate
candidate checkout set HISTORY_ANDROID_SOURCE_ROOT to that exact authorized
checkout. No auto-downloads, real traffic, device access or service startup.
