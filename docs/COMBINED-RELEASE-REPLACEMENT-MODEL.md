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
