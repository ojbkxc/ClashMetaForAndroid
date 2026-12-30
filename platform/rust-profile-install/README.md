# Rust profile install transaction (source-only, actual filesystem I/O)

Baseline `32ed0470eed9f1113f1980deb10df9b99f11b395`. This independent
Rust utility implements directory installation, durable checkpoint, exact
profile readback and rollback. It is not a parser/downloader, runtime/engine
starter, database implementation, Android UI or OS service. It does not alter
the old Go APK or replace existing Android profile installation until the
shared host/metadata adapter and device acceptance exist.

## Existing semantics and gap

Android `service/ProfileStorage.kt::replace(staged,destination,persist)`
currently backs up the installed directory into .previous, renames the
validated staged tree, writes metadata via callback and restores prior tree
on callback failure. `ProfileProcessor.install` completes the DB/FS pairing
under NonCancellable and exact `AccountImportFence.commitIfCurrent` for
account imports, with process/profile lock, old/new source and active
profile checks; profile notification occurs after installation. Old
`ProfileStorage.stage` never makes hardlinks into the live provider tree.

Those semantics must remain: validated candidate only, exact current
profile/account/source, previous valid tree retained until definite metadata
success, restore on definite failure, never notify/activate before the
transaction settles. A process/power interruption after directory rename
but before the DB commit can leave both old backup and new installed tree.
The next Android replace currently treats an existing backup plus installed
directory as a prior successful transaction; mere file presence is not
evidence that the paired metadata commit happened. This candidate makes
that uncertain state explicit instead of guessing/retrying.

## Actual layout and authority

For the new shared host, the caller provides one pre-existing trusted
private profile root on one filesystem. The fixed sibling names
`staged/`, `installed/`, `.previous/` and `.install-checkpoint` are
reserved for its authenticated profile/installation UUID. Android today
uses a different processing and imported/UUID directory layout; a future
adapter must migrate/provision this layout under the same existing edit,
account and profile locks, not reinterpret paths from an untrusted caller.
Never run the candidate against live user directories for evaluation.

The native host must hold its exclusive authorized edit/owner lease across
prepare, place, metadata CAS and settle. It verifies the private ancestors/
owner/ACL, same filesystem, and quiescence of any provider/cache writer.
This library is not a sandbox against hostile same-UID writers or symlinked
ancestors. A runtime cannot observe or modify the tree during the directory
swap: the host must block readers, reloads, connection selection, account
switches and competing imports appropriately. The contract does not
provide a parallel owner, network fallback, hidden DB or permission grant.

`fingerprint(&Path)` streams a bounded deterministic whole-tree SHA256
including typed length-framed relative file/directory names, file length,
per-file digest and empty directories; also returns the exact primary
config.yaml SHA256. It rejects non-UTF-8/ambiguous separator paths,
symlinks, Unix hardlinks, non-regular files, excessive cardinality/depth/
length and modified file/dir evidence. Limits are 4096 entries, path 1024
bytes, depth 16, each file <=32MiB, aggregate <=64MiB, primary nonempty
<=8MiB. A legacy tree exceeding a bound becomes unsupported/conflict
rather than silently dropped or changed. Correctness is under the host's
private-root/exclusive-writer boundary, not a cryptographic OS identity
proof. Fsync traverses both candidate/previous complete tree and directories
before the checkpoint. No raw node/path/URL credentials are stored/logged.

## API and exact receipt sequence

1. Use the Rust-only stage helper (`rust-profile-stage`) for complete raw
   transfer and normalize via parser lane. Its `PreparedProfile.primary_bytes()`
   are the exact installed primary bytes (not necessarily original input
   for converted formats); separately hash `runtime_bytes()` and require
   real pinned strict Meow validation of those exact runtime bytes.
   A syntax success alone is not a validation receipt. Compute exact
   account/profile source **binding** hash independently of input/config
   bytes. The candidate `Version` contains profile generation, source
   binding SHA256, installed primary/whole-tree fingerprint, actual
   validated runtime SHA and fresh host-generated transaction nonce.
   Prior legacy rows may supply verified old tree and exact source/
   generation with unknown runtime/operation (None); do not invent
   validation for them. New versions require runtime digest and nonzero
   operation ID. Validation is caller-provided trusted evidence, not
   something a public constructor can prove about Meow.
2. `prepare(root, profile_uuid, old_version_or_none, new_version,
   definitive_current_metadata)` requires settled authoritative metadata
   exactly matching the old identity, increasing generation and fresh
   operation, no prior checkpoint/orphan backup and exact tree layout.
   It syncs both trees and writes private, bounded, versioned fixed
   `LXINSL01` marker (SHA256 checksum, max 377 bytes) using create_new,
   fsync, same-directory rename and directory sync. The marker contains
   only opaque UUID/operation, generation and hashes. A marker is not
   a permission/validation receipt; checksum detects corruption, not
   tampering by an untrusted writer. Failure after an uncertain marker
   write requires recovery before another prepare. A crash before marker
   rename may leave a private marker temp; no installed bytes were moved.
3. Consume move-only live `Prepared.place(fresh_metadata_readback)`.
   Reverify marker and exact old/staged identities; atomically rename
   old to backup (if present), fsync root, then rename staged to
   installed, fsync root and verify exact installed/backup layout. A
   filesystem move error after checkpoint is not a successful rollback:
   preserve checkpoint and recover. Consume returned `CommitPermit`
   via `into_request() -> (profile, expected_old, candidate)`; exactly
   one compare-and-set request against authoritative store. This does
   not authorize commit independently: actual metadata adapter must
   atomically check account/issuer/source binding/current generation,
   operation ID, owner lock and transaction preconditions; same profile
   and nonce cannot commit twice. It must not send notifications or
   activate an engine until final checkpoint settlement.
4. Read actual durable metadata independently after all possible late
   commit effects have settled. `recover(root, profile_uuid,
   MetadataObservation::Settled { profile, installed })` finalizes only
   the exact new version (verified installed candidate, known prior
   backup or already clean) and retires exact old backup. If metadata
   was definitively unchanged, it reverses only recognized layouts:
   prepared, after first rename, after second rename, after rollback
   first step, or already restored. Candidate stays staged for caller
   to inspect/clean, prior installed restored byte-for-byte, marker
   cleared only at final fsync. Safe for absent old profile and duplicate
   tree hashes with different metadata identity (layout positions
   disambiguate).
5. Lost callback, concurrent/third metadata identity, unknown disposition,
   stale scope, corrupted checkpoint, unrecognized layout or partially
   removed backup are never guessed. `MetadataObservation::Unknown`
   returns Uncertain without touching trees; conflict/recovery errors
   preserve evidence. A restart cannot deserialize a new CommitPermit and
   replay a DB write. A new actual authoritative read can settle the
   existing checkpoint; a definitive unchanged row permits rollback only
   if the host has fenced every in-flight late effect. No checkpoint with
   orphan .previous is a Conflict, not implicit cleanup. Partial backup
   deletion after metadata commit is deliberately recovery-required.
   No automatic deleting unrecognized trees or overwritten profiles.

The Unix implementation requires actual file and directory sync. On other
platforms (including Windows), this first candidate refuses mutation with
UnsupportedDurability; a reviewed native durable directory-rename/flush
adapter and platform acceptance tests are required. macOS/Android compile
and actual filesystem semantics are not verified. Correct use also requires
native host restart recovery before serving profile readers, centralized
generation/authority and one metadata store; this utility doesn't stand
in for Room transaction or existing account fence.

## Validation

Pinned Rust 1.100.1 offline on Linux, strict lint/format/build plus Debug
11/11 and Release 11/11, zero ignored/filtered. Actual synthetic temp
directory operations include existing/new install success/rollback,
checkpoint and both rename crash layouts, fresh install without backup,
unknown/third metadata, lost callback against independently decoded
synthetic metadata file (file+directory fsync), malformed checksummed
marker/unknown schema, tampered candidates, partial/foreign backup,
symlink/hardlink and bounded primary refusal. A separate test really
starts the test worker twice, exits process with code 71 after the durable
checkpoint or placement without cleanup, and recovers the exact old/new
trees in the parent after a fresh metadata observation. This validates
process-exit recovery, not OS reboot/power-loss durability or actual
database/Room effects.

No live account/subscription, provider network, actual parser+Meow validator,
cross-process host edit-lock integration, Device/ARM64 JNI, Windows/macOS
native manager, Android upgrade/schema migration, APK or production release
tested or changed. All remain pending before removing the old path or
enabling the new version's production profile installation.

### Reading a committed profile

Under the same exclusive lease, pass fresh authoritative metadata and the
expected version to `project_installed`. The existing bounded fingerprint
scan captures only the primary bytes as it hashes them. A pending checkpoint,
stale metadata or changed cache prevents the projection from running. Return
only the display fields needed by the host and keep credentials local.
Ordinary fingerprint and sync calls retain no file contents.
