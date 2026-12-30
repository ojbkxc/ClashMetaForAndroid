# Local aggregate traffic history (candidate only)

The store contract below is now connected through the reviewed private Android transport,
foreground source adapters and Home UI; full Android build/device acceptance is
still required. It does not add a background collector. The active-ranking sample
feeds verified, bounded observed **deltas**, not subscription allowance, link
counters, or a top-20 cumulative snapshot, under a foreground observation lease
and an exact ready engine/profile scope before and after each sample. Missed/closed flows, unavailable identity, cross-day
intervals and retired samples are omitted or unknown; counts are partial lower
bounds, never a bill, complete browsing history, or definitive top-N.

## Scope, time, and clear

- Engine plus profile UUID owns one history. Existing profiles are not modified.
  Replacing/switching engines or subscriptions cannot read or clear another's
  history. Only one trusted service authority may instantiate the store.
- Each activation issues an in-process lease scoped to the existing
  `ConnectionScope` (engine/profile/owner epoch/generation), durable data epoch,
  and next sequence. Retire on foreground exit/disconnect/reload. Source must
  reset new-flow/day/clear baselines without claiming their earlier counters.
  No parallel/replayed callback can append under a retired lease.
- Positive observed bytes activate a durable ever-recorded marker; after first
  data this marker survives disconnect, empty periods, explicit clear, and
  process restart. No positive history means the card remains hidden.
- Periods are today, this month, last month in one explicit stored Gregorian
  calendar timezone. A timezone change refuses further writes, preserves data,
  and the UI must disclose the stored zone. No reinterpretation or guessed
  splits. Resolving a timezone transition requires a future explicit policy.
  Reads filter without deleting. Only a trusted forward append can atomically
  prune days earlier than the previous calendar month; idle data remains
  private until the next authorized write. Clock regression refuses.
- User confirmation must name the exact selected profile/engine and scope-wide
  reset (all three periods). Clear CAS checks durable epoch and revision, retires the live
  lease even on uncertain I/O, rotates the epoch, erases totals and keeps the
  ever-recorded marker. Success requires re-read of the complete durable ledger
  with zero day rows, no prior receipt, same marker/zone, new epoch and exactly
  revision+1. Failed/uncertain clear is not success: re-read the persisted
  epoch/revision and empty receipt, never blindly repeat with a new epoch.
  Historical records are unrelated to server subscription usage.

## Data and resource bounds

Each source batch has at most 12,288 already aggregated distinct rows and equal
upload/download totals independently in each application, website, and node
dimension, checked signed 64-bit arithmetic. Unknown is empty, distinct from
overflow. Application names require exact installed package proof; site labels
require verified catalog ID or registrable domain from a strict resolver
(no raw host fallback/IP); node labels require verified profile leaf and safe
label. Storage rejects malformed label shapes but cannot authenticate those
identities itself. Source adapters must resolve them before admission, and
use unknown for unsafe labels. Never log raw sample, label, digest, or history.

At most 62 calendar days, 32 named buckets plus unknown and overflow per
dimension/day. The first 32 distinct verified labels are preserved; further
labels are combined into explicit Other. One synchronized readAll gives the precise stored revision, epoch, calendar
zone, as-of civil day/millis, ever-recorded marker and all three periods.
Per period/axis show at most 18 named rows ordered by total bytes descending
then unsigned UTF-8 label bytes, followed by Unknown and Other if positive.
Other includes both daily overflow and all named rows omitted from the top 18,
so every axis independently conserves observed totals. The current-month
range is first day through as-of day; previous month is complete. Immutable
maps/lists have no mutable ledger objects. The rows remain sampled partial,
not definitive all-day top-20 when data has been bounded.
No independent duplicated history collector may be deployed; the shared Rust
model and Android storage must converge on one reviewed durable contract.

Candidate schema TRH2 (no released history format), persisted revision big-endian fixed fields and bounded length-prefixed UTF-8,
SHA-256 content checksum to detect accidental corruption (not authentication).
Contains only aggregate day buckets, opaque scope and epoch, and last accepted
observation receipt (owner/generation, sequence, capture clock, batch hash).
No per-flow ID/URL/IP/credential, exact per-connection timestamps or connection
relations. The receipt is required for atomic at-most-once settlement; exact
last digest retries return already applied, conflicting duplicates/gaps reject.
Reader distinguishes missing from unavailable/corrupt without overwriting.
No backup/export/remote API or diagnostic inclusion.

Android adapter is app-private, dedicated canonical noBackupFilesDir child,
single service writer authority with process-lifetime stable-inode file lock,
rejecting competing writer, uses bounded AtomicFile read, synchronous file write,
fsync and exact readback, maximum 2 MiB state and 16 MiB peak directory usage,
128 files. Never delete other scopes to make room. Actual host disk test uses
atomic rename and fsync; Android AtomicFile adapter only SDK-compiled, not
device-tested. Future production wiring must implement profile-deletion
cleanup, handle low storage/uncertain commit, maintain a single writer/foreground
lease and settle persisted sequence before advancing source marks. The default
store enforces a 30-second forward capture interval, including across owner
rotation. For the same owner elapsed monotonic time must also advance by 30s.
Foreground callers check canCapture before performing their one bounded native
read; THROTTLED cannot be billed or advance a source baseline. Exact already
committed receipt retries bypass the cadence without writing; a new source
re-baselines rather than guessing disappeared flows. First sample may be zero;
positive data can appear only at a later authorized cadence. Do not rewrite
up to 2 MiB per 3-second UI poll. Still benchmark real storage and battery;
no continuous sampling/background polling. No device power-loss, battery,
filesystem, process death or runtime data-plane validation claimed.
