# Versioned autostart intent section (standalone candidate)

This crate models one **extension section** for the existing host journal
and its authoritative owner/effect transaction, not a second store or
owner. No production host file path, OS manager, registration, execution,
startup grant, network or installer is implemented. The existing
HostJournal source/version and all Android/desktop production paths remain
unchanged. It consumes the existing pure autostart and lifecycle types.
The extant host journal format LXJRNL01 does not yet contain this section;
a reviewed outer-journal schema migration and aggregate fsynced owner CAS
must precede integration. This candidate does not decode LXJRNL01 bytes;
its migration consumes the trusted result of the eventual outer reader
and verified prior preference lookup.

## Migration and persistent section

- If prior startup preference is verified Explicit, use its exact revision
  and value, especially Off, regardless of the current product default.
  Only **authoritative absence** with approved product-default policy
  creates On. Unknown/corrupt/unreadable fields reject migration; never
  treat an empty/invalid section or failed legacy read as absent.
- No migration edits or returns a new engine Intent, grants UserStart, sets
  resume_on_boot, proves OS permission or marks startup registered.
- Format LXAUTO01 is strict fixed/tagged binary, bounded to 512 bytes, no
  arbitrary strings, profiles, credentials, commands, descriptor path,
  XML/units, or device/host data. It stores installation/platform,
  extension & preference revisions, operation highwater, pending attempt
  and one historical receipt. SHA-256 binds the normalized, length-framed
  launcher descriptor and pin rather than saving its raw contents.
  A fresh **trusted host CSPRNG** proposal nonce + installation and monotonic
  issued serial derive the operation identity; the serial never rolls
  back/reuses. An appended checksum detects accidental corruption, not
  malicious writers. The enclosing authoritative journal must still verify
  its full record checksum, lock identity, permissions, revisions and
  durable CAS before using this data. Recomputed malformed version/tag/
  trailing bytes remain rejected. Unknown schema is never auto-reset.
- Off may be committed while an older Enable operation is unresolved;
  it never clears that attempt or permits a new On. The existing host
  must fence future *engine resume* with the actually persisted Off
  choice, even if OS registration remains enabled temporarily. No
  recovery outcome amends the newer preference. No OS state is inferred
  from this commit.

## Proposed durable admission and reconciliation

1. Under the existing host's single owner/effect lock, authenticate the
   trusted registration actor, check the real current lifecycle and
   permission/manager readback. Prepare only when the prior extension
   revision and actual enclosing transaction are current. Reuse existing
   Startup plan/admit checks (fresh verified manager observation,
   prior state, desired action and exact scope). A candidate record
   contains Pending, an operation attempt, **not** a service change.
2. Host writes the proposed extension as part of the same authoritative
   outer record CAS, including all aggregate state/lock validation, fsync
   and readback. Only the winning fresh proposal has a move-only
   Proposed value. Confirm durable must be called **only** with a
   newly successful, atomically fsynced CAS by that specific proposal
   (prior and after outer transaction, exact re-read extension and exact
   fresh current observation). The pure library cannot attest a physical
   fsync, and an echo of expected bytes is not a commit receipt. Distinct
   proposal nonce prevents another concurrently prepared proposal from
   aliasing the committed attempt. The owner/effect lock spans actual
   dispatch; the resulting move-only permit exposes only the admitted
   descriptor/action. There is no dispatcher in this crate.
3. Lost confirmation, crash, error or unknown manager outcome leaves
   Pending in durable data. Deserialization restores data, **never**
   an admission permit or an operation to replay. A second proposal is
   blocked until verified definitive settlement.
4. For normal settlement consume the same permit, verify exact pending
   record, correlated independent after-readback, monotonic clock
   ordering (actual settle time after durable dispatch admission, actual
   observation at or after definitive settlement, no future/expired data),
   still-current owner, installation, preference and descriptor, and
   positive proof no late external effect is possible. The existing
   autostart contract verifies actual manager disposition, not expectation.
5. On new owner/recovery, reconcile without resurrecting the old permit.
   Require same stable installation/platform and target descriptor pin,
   correlated old operation identity, authoritative current owner scope,
   independently verified stable actual after-readback and explicit
   no-late-effect proof. For different owner require higher owner serial,
   distinct nonce/revision and definitive prior owner fencing; monotonic
   timestamps from different boots are never directly compared. Same
   owner requires strictly newer observation sequence and valid timing.
   Only actual desired target state or exact unchanged prior state
   releases Pending. Foreign/mismatch/unknown/permission failure remains
   blocked. Recovery receipt is *historical observed disposition*, never
   a verified success for the current preference. A newer preference Off
   gets preserved and may subsequently request an authorized disable
   after fresh observation. A Mac agent Disable target requires verified
   absence (unregister), not permission revoked or merely disabled.
6. The enclosing writer must persist every preference/admission/settlement
   CAS under the same owner and refuse next dispatch on uncertain write.
   Restoring the historical receipt from storage does not advertise current
   On/Off; actual current status always needs a new native observation.
   Version rollback, ownership substitution, or losing the authoritative
   journal cannot be made safe by this checksum alone.

No OS operation was executed, no existing HostJournal record was read or
written, no production API deployed. Existing engine boot policy remains
unchanged: the journal still requires its own prior authorization, real
recovery, valid profile and readiness. This library has no engine
authorization interface at all.

## Verification

Rust 1.100.1, pinned dependencies (same already-used sha2 0.10.9), offline:

    cargo test --locked --offline
    cargo test --release --locked --offline
    cargo fmt --all -- --check
    cargo clippy --locked --offline --all-targets -- -D warnings
    cargo build --locked --offline --release

Eight contract tests cover legacy Explicit Off persistence, authorized
default only on verified absence, corrupt/unknown codec rejection,
concurrent proposal uniqueness, failed durable proof, stale/expired
observations, exact readback settlement, no replay after crash, old
owner/boot and descriptor/installation checks, newer Off during unresolved
Enable, foreign/unknown/readback/permission rejection, and real **synthetic
temporary local-file** fsync/rename/directory-fsync roundtrips with pending
and settled sections on Linux for all five platform descriptor types.
The test file contains only synthetic data and is removed at test exit.
This proves codec/data persistence in the fixture; it is not actual
HostJournal migration, aggregate transaction atomicity, killed process or
power-loss testing, nor native manager operation or Windows/macOS testing.
Actual host integration and migration, owner locking, OS privilege and
readback, launcher/controller readiness, and native device QA remain
unimplemented and must not be displayed as working startup support.
