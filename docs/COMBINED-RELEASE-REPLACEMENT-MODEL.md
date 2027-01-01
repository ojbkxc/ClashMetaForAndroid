# Combined release replacement model (offline candidate only)

The existing sign/publish and add-only gates remain unchanged. A published
21-file Android+desktop v2.0.4 is not an eligible input to the four-file dual
tag refresh or the add-only workflow. Do not delete the desktop files to turn
it into a four-file release.

The pure model in tools/combined_release_replacement_model.py verifies:
- exact 21 original asset names, IDs, digest, size, canonical URLs, source/tag,
  stable release ID/metadata, Latest ID and unchanged v2.0.3 identity; exact single Go updater marker and strictly increasing Android versionCode even if versionName/tag stay v2.0.4;
- independently downloaded old bytes and their exact checksum sidecars/index;
- exact new four signed-pair files and seventeen desktop files, their byte
  hashes and sidecars, and a review digest binding old and new generation;
- each one-write intent and complete after-state, including confirmed immutable
  newly allocated asset IDs; any unrelated or unknown observation refuses
  further automatic writes;
- rollback deletes only acknowledged newly uploaded IDs, and re-uploads exact
  backed-up original bytes. Original IDs are not recoverable once deleted;
  this model never claims otherwise. Both API-ID and canonical public byte
  inventories must match all 21 for successful replacement or rollback.

This does not validate actual APK signatures or the provenance of a desktop
binary. A future implementation must independently authenticate both Android
source build receipts, historical signer/package/version/R8, exact signed-pair
artifact ZIP, all six same-source desktop build-only artifact ZIPs and strict
archive manifests, and bind those receipts to the reviewed new bytes before
any write. Existing verified helpers may be reused but must not be weakened.

No CLI, workflow, live API adapter, publication action or old-release deletion
is implemented here. The hypothetical write-side operation names in the model
are testing state transitions, not instructions to directly invoke APIs.
GitHub does not offer atomic multi-asset CAS. A sequential edit of publicly visible canonical filenames necessarily creates a transient mixed or incomplete generation; neither successful rollback nor final readback makes that interval atomic. The model does not guarantee users never observe it. A future publication design must explicitly account for this limitation. An eventual separately reviewed
workflow needs the existing android-stable-release lock, independently
retained backup and fsynced intent/receipt journal, immediate before/after API
leases, bounded canonical readback, and fail-closed reconciliation for lost
receipts or foreign state. A crashed runner can leave incomplete replacements;
manual recovery must use the journal and exact owned IDs rather than retry.
Only a fully verified new public generation can be considered for separately
authorized older-version cleanup. This model never deletes an old release.


## Durable offline intent and receipt journal

The separate `tools/combined_release_replacement_journal.py` is a local,
POSIX-only companion to the pure lease. It has no command-line entry point,
network library, live adapter, or publication path. The fixture simulator is
the only action adapter in this slice. A future authorized workflow still
requires a distinct review of actual API credentials, source/signing receipts,
lease enforcement, transient public availability and rollback policy.

Each new journal lives in an exclusive owner-only 0700 directory, with a
0600 regular file, no symlink/hardlink adoption, and a non-blocking exclusive
file lock while writing. Each bounded canonical NDJSON event has a sequence,
prior-record hash and SHA-256 receipt hash. The file is fsynced before an
intent may be returned or a receipt considered durable; creation also syncs
the directory and parent. Partial lines, unexpected files, invalid grammar,
chain mismatches, changed backups or ambiguous ownership are preserved and
refused, never trimmed/repaired automatically. This is local crash
consistency, not tamper-proof signed storage: a privileged actor could
rewrite an entire valid chain or remove a complete suffix. Future live
integration must retain the plan and journal independently with an
authenticated tip/backup audit, not treat local hashes as source authority.

Events record the reviewed plan digest, an exact before-state digest and
owned action, complete after-state and exact upload receipt, definite
synchronous non-mutation failure, rollback admission, terminal refusal and
final independent API/public byte inventories. Replay uses the existing
`Lease` to recompute each action, exact old and newly owned IDs, seen IDs,
and rollback ownership. The original 21-file backup is remeasured on replay.
An unresolved durable intent blocks restart even if the newly observed state
still matches the previous state: a lost response may have completed later.
No ID or success is inferred from a matching asset name/digest or observed
metadata/tag change. A complete exact clean history can resume offline
simulation only after exact current observation. Any foreign restart
observation records a terminal refusal on attempted resume. Read-only
inspection shows known IDs and pending intent without granting write
authority; it cannot repair or automatically replay an operation.

Synthetic tests exercise complete 21-asset replacement, restart and partial
rollback with exact newly allocated IDs, lost delete/upload/metadata/tag
receipts, mismatches, changed backups, corrupt/torn records, fsync failure,
private modes, concurrent lock and symlink rejection. The tests never invoke
GitHub or operate on actual release assets.
